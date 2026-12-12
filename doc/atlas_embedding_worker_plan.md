# Implementation handoff: draft and writing-thread embeddings

## Outcome and scope

Add local BGE-M3 embeddings for the latest published writing-thread summary and for drafts that are long enough. Saving a draft or publishing a thread summary must not wait for inference. A person who writes continuously should get periodic updates without ever needing to stop typing.

Keep one supervised embedding worker alive on the VM. It polls Postgres for work, starts the Python/model process only when needed, shares the loaded model across batches, and unloads it after a period of inactivity. Keep nightly Atlas grouping and UMAP on their existing schedule; they must no longer start a second BGE-M3 process when the persistent worker is enabled.

Not in scope: a new public API, client changes, passage embeddings, pgvector, a new external service, or a change to AI consent. Do not commit, push, or deploy unless separately requested.

## Existing code to reuse

- [`process_writing_atlas.rs`](../src/bin/process_writing_atlas.rs) is the current one-shot CLI. [`processor.rs`](../src/entities_v2/derived_context/writing_atlas/processor.rs) owns the Rust-to-Python JSON-lines subprocess and its deadlines; reuse that IPC and its credential isolation.
- [`worker.py`](../workers/writing_atlas/worker.py) already loads BGE-M3 lazily on the first `embed` request and reuses it for the life of the Python subprocess. Keep the pinned model and the existing output shape; don't load the model in Axum or introduce an HTTP model server.
- [`persist.rs`](../src/entities_v2/derived_context/writing_atlas/persist.rs) already finds missing finalized embeddings, checks eligibility, safely saves vectors, and marks an Atlas dirty. Move the missing-embedding work to the persistent runner in its new deployment mode, rather than rebuilding the finalized persistence path.
- [`writing_thread/persist.rs`](../src/entities_v2/working_memory/writing_thread/persist.rs) has the revision- and claim-guarded `finish` operation that saves `title`, `ongoing_question`, `journey_summary`, and `compiled_revision`. Enqueue only when that update actually succeeds.
- [`records/trace`](../src/entities_v2/records/trace) owns trace mutations. Find the shared committed-write path for draft `title`/`content` changes, including journal draft routes, and use it rather than adding enqueue logic to each HTTP handler. Cover any alternate write path that does not use that helper.
- The [existing Atlas migration](../migrations/2026-11-27-110000_writing_atlas/up.sql) has the eligible finalized-trace view and cleanup triggers. Preserve its finalized-only meaning and existing AI gates. The [production runner](../ops/writing-atlas/run-pilot.sh) currently starts a new container per run; its defaults are 0.5 vCPU and a 4 GB memory limit, not measured model usage.

## 1. Store only the latest state and vector per source

Add one Atlas-owned table for the two new source types. A name like `atlas_embedding_sources` is fine. The row is both the durable work request and the latest saved projection; there is no row per autosave or embedding attempt. Use native foreign keys with `ON DELETE CASCADE` for the two optional source IDs, a check that exactly one is set, and uniqueness per non-null source ID. Keep the existing `trace_embeddings` table for finalized traces only.

Suggested fields, adapting names to existing conventions:

| Fields | Purpose |
| --- | --- |
| `id`, `user_id`, `draft_trace_id`, `writing_thread_id` | Private source identity and owner. The row ID is new if a previously purged source becomes eligible again. |
| `requested_revision`, `requested_hash`, `due_at` | Latest desired input and the earliest time it may run. `due_at = NULL` means no work pending. |
| `last_started_at`, `claim_id`, `lease_until` | Cooldown and restart-safe claim. A claim token is new for every attempt. |
| `embedded_revision`, `embedded_hash`, `model_revision`, `embedding`, `embedded_at` | Latest saved 1,024-dimensional result and the exact input it represents. |
| `attempt_count`, `retry_after` | Small retry policy; reset when the input changes or an attempt succeeds. |

Index due rows. Hash the exact canonical model input, not the trace's metadata or timestamp. Store no second copy of text, no historical vectors, and no raw excerpts in logs. A trace or thread does not need to be newly registered with Atlas just to enqueue its private projection: gate it on the same existing owner and AI eligibility rules. Keep Atlas initialization and finalized-vector coverage as they are today.

### Thread summary jobs

- In the same transaction as the accepted `writing_thread::persist::finish`, upsert the desired embedding for that published summary. A rejected/stale LLM completion must never enqueue. Reuse the existing revision/claim comparison.
- Use one input made from the title, optional ongoing question, and journey summary, in a stable order with explicit separators. Do not feed back the linked trace bodies or generate a separate question vector in this version.
- Record the published `compiled_revision` and the input hash. Queue immediately if the content has changed. If the exact input, embedding recipe, and model revision match the saved vector, keep it and advance its revision metadata without running the model again.
- Distinguish the last published summary from later changes to the thread. Do not embed an invalidated summary after a member becomes encrypted/ineligible or is removed. Purge its derived vector and wait for a newly accepted eligible summary. Do not trigger another LLM completion just to create the embedding.

### Draft jobs: leading update and a cooldown, no debounce

Start with a 500-character threshold (trimmed body, not bytes; ordinary eligible unencrypted draft) and a 10-minute cooldown measured from the last **started** attempt. Keep those values together in the backend and make them easy to tune. No daily per-draft cap in the first version.

- On the first eligible committed save, queue the draft immediately. For later meaningful title/body changes, set the due date to `max(now, last_started_at + 10 minutes)` for the first pending update. Subsequent autosaves update the pending revision/hash but **do not extend the due date**. A hash comparison ignores unchanged canonical input and non-text edits; don't use a character-count delta as the only change detector.
- Claim the latest eligible revision when the worker actually starts. Keep one in-flight attempt and at most one coalesced pending update for a draft. No unchanged input should be processed again. If text returns to the version already embedded, clear redundant work unless a model/recipe refresh is necessary.
- If there is another edit during inference, keep the result for the exact version that was read, as long as the source is still eligible and no newer vector has already been saved. Do not mark it current or clear the newer request. That request remains due at the cooldown boundary or immediately afterward if the boundary has already passed. Rejecting all results whenever the draft version changes would starve continuous writers.
- If the draft drops below the threshold, becomes blank, is finalized, archived, encrypted, transferred, or deleted, invalidate the pending work and remove the private draft vector. The same applies if its journal becomes encrypted or the user loses AI eligibility. A result from before invalidation must not recreate the row.

Example: the first attempt starts at 14:02. Continuous autosaves keep replacing the desired input, but the next pass can start around 14:12, then 14:22. If there are no more edits after that, there are no more passes. The times are eligibility targets, not deadlines or promises about capacity.

### Optional follow-up: reuse at finalization

For the first release it is fine to let the ordinary finalized path embed the final trace once and discard the draft projection. If reuse fits the implementation cleanly, copy the draft vector into `trace_embeddings` only in the finalization transaction and only when the finalized trace is Atlas-eligible and the exact input hash, preprocessing/sampling recipe, and model revision match. Preserve the existing finalized row shape, write current `source_version`, and mark the Atlas dirty as the usual path does. Never promote an approximate or older draft vector. A different draft truncation recipe would prevent this reuse. Don't let this optimization delay the initial rollout.

## 2. Run a persistent supervisor, not a cron-launched model

Add CLI modes such as `--embedding-worker` (persistent) and `--group-only` (one-shot). Preserve existing one-shot behavior for local tools and rollback until production has switched. Keep nightly Atlas grouping and UMAP in `--group-only`; this mode must never call `embed`. Leave hosted naming behavior separate.

The persistent Rust process:

1. Polls an indexed queue about every **20 seconds** when idle. A save only writes the durable row, so a restart or missed poll cannot lose work. There is no HTTP wake-up route and no Docker launch per autosave or per poll.
2. Claims a small batch using `FOR UPDATE SKIP LOCKED` and a bounded lease, then commits. Prioritize first draft embeddings and due draft refreshes over bulk finalized backfills; thread summaries also run ahead of bulk backfills. Keep some capacity for old work so constant drafting cannot starve all other jobs. Reuse the finalized gap scan for bulk and ordinary finalization work; it does not need one new queue row per finalized trace.
3. Loads the canonical input and its actual revision, verifies ownership/eligibility, and calls the existing offline Python process. Do not hold database locks or a transaction open during inference. Keep batches small (start with the existing limit of up to eight inputs), a per-call timeout, and the existing embedding width/finite checks.
4. Persists each result in a short transaction. Match the row ID and current claim token, recheck lifecycle/consent, and update only an existing row. Store the captured input revision and hash. Do not use an unguarded upsert for completion, and don't overwrite a newer vector or clear a newer request. If the claim expires or a relevant row was deleted, discard that result and let the rightful claim finish.
5. Keeps the Python child and model warm for **15 idle minutes**, then shuts down only the child. The inexpensive Rust poller stays alive. This window is intentionally longer than the draft cooldown so a continuing session can reuse the warmed model. Kill a timed-out child; lazily start a fresh one on the next eligible batch. Let a supervisor restart the Rust process on unrecoverable errors. An expired lease lets unfinished work recover after restart.

Use a small backoff with a bounded number of retries; never hot-loop on a failing input. Draft retries respect the per-draft attempt cooldown. A failed attempt must not erase a previously valid vector. Retry on a newer meaningful input and distinguish that from a permanent failure of the old revision.

### Coordinate with the nightly job and protect the VM

- Run only one BGE-M3-owning worker instance on the VM. Use one Compose service with a restart policy and a separate singleton lock or equivalent protection against accidental duplicate invocation. The daemon must **not** hold the existing global Atlas run lock for its lifetime: it would block nightly grouping and naming. Don't enable the daemon while a legacy grouping job that embeds is running or scheduled.
- In group-only mode, don't publish a partial snapshot solely because the embedding worker hasn't finished yet. Select grouping work that can use a complete set of eligible embeddings; skip users still awaiting embeddings without repeatedly selecting the same user. Keep serving their last valid snapshot, and let the existing dirty/revision mechanism pick them up later. The embedding worker marks a user's Atlas dirty after saving new finalized embeddings. Draft and thread vectors do not mark the Atlas dirty or enter clusters, UMAP, or recommendation candidate pools.
- Start at the existing deployment budget: **0.5 vCPU**, **4 GB memory limit**, no swap beyond that limit, one model process. Measure peak RAM with the API, PostgreSQL, and a nightly grouping run present on the 8 GB VM. If the tasks contend, coordinate warm-child shutdown or stagger compute before increasing limits. Do not assume the worker uses all 4 GB; it is a limit, not an estimate.
- Queue polling is cheap, and loading the approximately 2.1 GB model weights from local disk is the expensive cold-start step. There is no external embedding charge. Record queue wait, model-load time, warm inference time, batch size/chunk counts, peak RSS, attempts per draft, and failures/expired claims by job kind. Don't record input text or vectors. Treat the 10-minute rule as spacing between attempts, not an SLA for a returned result.

## 3. Invalidation and access rules

- Apply the current Atlas AI eligibility predicate, including the admin/user switches and account type. Don't add a separate consent setting in this change. Recheck eligibility before sending text to the local subprocess, before publishing, and in future read paths.
- Job/result rows are private derived data. Use cascades for owner/source deletion and durable cleanup in the existing lifecycle paths or DB triggers for status/encryption changes, including bulk updates. Extend or reuse the existing AI revocation cleanup to remove both new kinds of rows; the new table does not necessarily have an Atlas row to cascade through. Do not allow a prior thread summary to keep producing an embedding after its source has been invalidated.
- Keep the scopes of existing APIs: finalized `trace_embeddings` and the current Atlas are the only related-trace candidate pool. A future owner-only feature may use a draft vector as a query, but do not wire it into recommendations now. Do not expose raw vectors, hashes, claim state, or source text in general trace/thread responses.

## 4. Implementation order and verification

1. Add migration, state transitions, embedding-only runner, and logs. Enable thread enqueueing first and confirm it stores a vector for the accepted revision without adding latency to the existing generation response.
2. Exercise the finalized-embedding handoff and group-only runner locally. Verify both worker modes against a disposable DB before changing a real cron. For production rollout, apply the migration and ship compatible binaries; ensure the old VM job isn't running, switch the nightly entry to group-only, then start the persistent service. Verify that new finalized traces get vectors and a later nightly pass picks up the dirty Atlas. Keep a rollback path: turn off the persistent worker before restoring the legacy nightly command.
3. Enable draft scheduling after measuring queue wait, cold and warm inference, and VM headroom. Benchmark using short synthetic text in the actual limited container; include a longer draft batch and an idle unload/reload check. Verify the worker stops retaining model RAM after the idle window and recover a job through a forced process restart locally.
4. Keep tests lean but cover these cases explicitly:
   - Below 500 characters: no job. First qualifying save: due immediately. Frequent edits over 30 minutes: one pending row, no postponed due time, and repeated updates spaced at least ten minutes apart. If editing stops, no periodic work remains.
   - An edit during inference can still save the older vector with the correct version; it doesn't clear the newest request. A replaced lease or source must not let an older completion overwrite new state.
   - Finalization, deletion, trace/journal encryption, and AI opt-out remove the derived vector and block a stale completion. Another user's input or embedding can't be retrieved as part of the work.
   - Thread generation queues only the accepted revision; an unchanged generated input does not trigger another inference. A warm worker handles thread, draft, and finalized work without launching another BGE process. Group-only computes only grouping/UMAP.

Use an injected or explicit clock for cooldown/lease tests rather than sleeping. Document the commands, flags, and what you measured. Leave any unrelated worktree changes untouched.

## 5. How Hupo normally deploys Atlas changes

This is a runbook, not authorization to release. The usual path is `./deploy.sh`: it builds the API image `atlas-<commit>` from `git archive HEAD` (never the working tree) with the root `cloudbuild.yaml`, then runs `deploy-api-pilot.sh` on the VM. `./deploy.sh --worker` also builds the worker image with `ops/writing-atlas/cloudbuild.yml`; switching the worker on the VM stays manual (below). The steps below are what the script does, for when it must be done by hand.

### Local commit and build

1. Review the staged diff, run focused checks, and commit only the requested changes. Inspect the commits between `origin/main` and the intended release; staging a clean commit does not make unrelated ancestors safe to ship. Push `main` only if requested (for example, CPD), and never force-push. Don't stage local exports, generated reports, `.env` files, or unrelated ops changes.
2. Archive the **exact commit**, not the working directory. Build both images from that archive when the API and worker must agree on the snapshot or schema. A worker-only change can use a worker-only Cloud Build configuration; don't restart the API unnecessarily.

```sh
atlas_commit="$(git rev-parse --verify HEAD)" # After verifying this is the intended release.
atlas_tag="atlas-$(git rev-parse --short=12 "$atlas_commit")"
atlas_release_dir="$(mktemp -d /tmp/hupo-atlas-release.XXXXXX)"
git archive "$atlas_commit" | tar -x -C "$atlas_release_dir"
gcloud builds submit "$atlas_release_dir" --project=ppdc-infra \
  --config="$atlas_release_dir/cloudbuild.yaml" --substitutions="_RELEASE_TAG=$atlas_tag"
gcloud builds submit "$atlas_release_dir" --project=ppdc-infra \
  --config="$atlas_release_dir/ops/writing-atlas/cloudbuild.yml" --substitutions="_RELEASE_TAG=$atlas_tag"
```

Wait for Cloud Build `SUCCESS` and verify both registry tags exist. The standard names are `eu.gcr.io/ppdc-infra/ppdc-backend-api:$atlas_tag` and `eu.gcr.io/ppdc-infra/ppdc-writing-atlas:$atlas_tag`. A successful API compile does not mean the worker image has finished publishing.

### VM switch and verification

- The production VM is `matieregrise-server`, project `ppdc-infra`, zone `europe-west9-a`. Use `gcloud compute ssh` with a bounded connect timeout and SSH keepalives. The app Compose file is `/home/mathieu/docker-compose.yml`, project `mathieu`; the Atlas helper bundle and model bind mounts live under `/home/mathieu/writing-atlas-pilot/`. Scheduled jobs run as Linux user `mathieu`; the SSH login may be a different user. Inspect only relevant cron lines or counts, not secrets in the crontab or Compose environment.
- Before touching production, check `/healthz`, disk headroom, the API/worker image IDs, and the running DB container ID. Pull both exact tags before switching either. Run a synthetic offline worker smoke test in the published image and retain the current worker image under an explicit rollback tag. If space is insufficient, stop and ask rather than broadly pruning images, containers, or volumes.
- Use the VM's `deploy-api-pilot.sh "$atlas_tag"` for the versioned API switch. It saves the old API image under a rollback tag, recreates only `web-server`, checks readiness on `http://localhost:3000/healthz`, and validates/reloads nginx. On API readiness failure it restores the previous image. The [API startup](../src/main.rs) applies embedded migrations before serving; Atlas workers don't run migrations. Keep the migration compatible with rolling the API image back, and never automatically run down migrations or replace the database container.
- Point `hupo-writing-atlas:local` at the verified versioned worker image. Install only the release-matched Atlas helper/Compose files needed by the change, with backups of anything replaced. Don't copy a whole working directory or a local production environment onto the VM. The current wrapper inherits runtime configuration from the running API and keeps it out of stdout and command-line arguments.
- Verify `https://api.hupo.fr/healthz` and the new route or contract when applicable. A protected route returning `401` without a session confirms the auth boundary, not a successful authenticated request. Use an authorized test account if a real response must be tested; do not read a user's auth tokens. Confirm the DB container ID is unchanged and report the deployed commit/tag and any refresh still pending.

### The persistent-worker switch is an extra step for this feature

Check the flags and filenames in the release before operating the VM. The intended ops bundle uses `run-pilot.sh group-only`, `embeddings-up`, `embeddings-down`, and `embeddings-logs` with [`embedding-worker.compose.yml`](../ops/writing-atlas/embedding-worker.compose.yml). For a first rollout, after the API is healthy and the migration is applied:

1. Verify no old legacy Atlas `group` job is running. Preserve the current `mathieu` crontab and change **only** the scheduled Atlas grouping command from `group` to `group-only`. Keep its schedule, normal budget, and logging, and leave the hosted naming and unrelated cron entries alone.
2. Start the single persistent embedding service with `bash run-pilot.sh embeddings-up`. A persistent worker uses Compose `up -d`, not the one-shot `docker compose run --rm` used by grouping. Check `embeddings-logs` for healthy polls, bounded memory, and successful batches. Use metadata counts or synthetic examples, never production journal contents, to verify writes.
3. Check that a new eligible finalized trace for an **initialized Atlas** gets a vector and that a later group-only run publishes the dirty snapshot. Check draft and thread jobs separately: their trigger and queue are independent of the finalized backfill scan. The next nightly pass can refresh the map without starting another model process.
4. To roll back, first stop the persistent service (`embeddings-down`), then restore the previous worker tag and legacy `group` cron line if needed. Use the retained API rollback image if the API must be reverted. Leave the additive database migration in place unless a separately reviewed database change is necessary.

If SSH drops during the switch, first re-read the actual running image IDs and health before retrying. A disconnected local SSH process does not prove the remote deploy failed. Continue from the verified state; don't blindly recreate services or change unrelated configuration.
