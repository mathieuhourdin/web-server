# Deploy the Writing Atlas worker

1. Deploy the API and apply its migration. The worker does not run migrations.
2. Download the exact public model revision listed in the
   [playground instructions](../../playground/pipeline/README.md). Make the local
   model files readable by container UID 10001. Nothing downloads at runtime.
3. On the VM, set the job's private Compose inputs: `WRITING_ATLAS_DATABASE_URL`
   (on the same Compose network as the database), `WRITING_ATLAS_MODEL_PATH`
   (the absolute host model directory) and `WRITING_ATLAS_MEMORY_LIMIT`. Use an
   offline benchmark to choose a memory limit that leaves headroom for the API
   and Postgres. Default CPU quota is 1 vCPU; there is no GPU.

Use the same Compose project and base file as the deployed API, and add the
atlas file as an override. From the repository root (adjust the base name and
project to match your environment):

```sh
docker compose -p mathieu -f prod-docker-compose.yml -f ops/writing-atlas/compose.yml build writing-atlas
docker compose -p mathieu -f prod-docker-compose.yml -f ops/writing-atlas/compose.yml run --rm --no-deps -T writing-atlas
```

Run the second command manually for the pilot before adding it to cron.
A nightly crontab example is in [ops/cron/production](../cron/production/writing-atlas.crontab.example).
A Postgres advisory lock prevents overlap. The ten-minute compute budget
(overridable via `WRITING_ATLAS_BUDGET_SECONDS`) stops the model job; progress
is retained after each batch. The worker discovers accounts that have opened
Atlas and still allow AI,
rotates accounts between batches, and takes newer pending traces first within
each account. It only re-embeds for an explicit model/recipe revision change,
not ordinary edits to finalized writing. Very long inputs are sampled across
their length. Clustering is capped at 2,000 traces sampled across the user's
timeline; the saved result reports both counts. A failed or interrupted
refresh does not replace the last good snapshot.

## Production pilot helpers

`./deploy.sh` (repository root) builds the API image from a clean archive of
`HEAD` with the root `cloudbuild.yaml`, then runs `deploy-api-pilot.sh` on the
VM. `./deploy.sh --worker` also builds the worker image from `cloudbuild.yml`
here, tagged with the same `atlas-<commit>`. Never upload the working tree with
journal exports or local configuration.

On the VM, the pilot directory contains the two Compose files and helper
scripts. `fetch-models.sh` downloads and verifies the public weights.
Pull the versioned worker image and tag it `hupo-writing-atlas:local` for the
Compose file. The `smoke-pilot.sh embed` and `smoke-pilot.sh describe` commands
use synthetic input, no network and no database, and report peak memory.

`deploy-api-pilot.sh <versioned-tag>` replaces only the API container and
keeps the preceding image as a local rollback. Older API images are then
removed from the VM; every release stays in the registry. Once the account is eligible for AI,
`run-pilot.sh group` runs a bounded grouping pass and `run-pilot.sh enrich`
processes pending descriptions. Each helper uses the existing Compose network;
the DB connection string is inherited from the API without writing a second
copy to disk. These commands do not install cron entries.

## Persistent embedding worker

`process_writing_atlas` has four modes:

| Flag | Lifetime | Loads BGE-M3 | Does |
| --- | --- | --- | --- |
| *(none)* | one-shot | yes | legacy: embeds missing finalized traces, then groups |
| `--group-only` | one-shot | never | grouping and UMAP for users whose finalized vectors are complete |
| `--embedding-worker` | persistent | lazily | draft, thread-summary and finalized embeddings |
| `--enrich` | one-shot | no (summary model) | offline titles and summaries |

The worker polls `atlas_embedding_sources` (and the finalized gap scan) every
`WRITING_ATLAS_POLL_SECONDS` (20). Saves never wait for inference: DB triggers
write one durable row per draft or thread, and the worker claims it with a
lease. One Python child is started on the first batch and stopped after
`WRITING_ATLAS_IDLE_UNLOAD_SECONDS` (900) without work; a call is killed after
`WRITING_ATLAS_EMBED_TIMEOUT_SECONDS` (300). The draft threshold (500 trimmed
characters) and cooldown (10 minutes from the last started attempt) live in
the SQL functions `atlas_draft_embedding_min_chars()` and
`atlas_draft_embedding_cooldown()`; change them with a migration.

Advisory locks: grouping and naming take `(2138600462, 919)` per run; the
model owner takes `(2138600462, 920)` for its lifetime. A legacy run exits
while the worker is up, and a second worker exits with an error.

Rollout (copy `embedding-worker.compose.yml` into the pilot directory first):

1. Deploy the API image (it applies the migration) and pull the new worker image.
2. Make sure no legacy `run-pilot.sh group` is running, then switch the nightly
   cron line to `run-pilot.sh group-only`.
3. `bash run-pilot.sh embeddings-up`; watch `bash run-pilot.sh embeddings-logs`.
   New finalized traces should get vectors within a poll or two; the next
   nightly pass picks up the dirty Atlas.

Finalized trace indexing and grouping are available without generative AI
agreement. Draft and thread-summary embeddings and all generated descriptions
still require agreement. When changing this eligibility policy, deploy the API
first so it applies migrations, then recreate the persistent embedding worker
with the matching image. No new cron is needed.

Rollback: `bash run-pilot.sh embeddings-down` first, then restore the legacy
`run-pilot.sh group` cron line. The new table is ignored by older binaries.

Logs carry counts and timings only (no text, hashes or vectors):
`embed kinds=… batch=… cold=… elapsed_ms=… child_peak_rss_kb=…` per call
(`cold=true` includes the model load), and per batch `sources claimed/saved/
discarded/skipped/failed/recovered` and `max_queue_wait_ms`. Before raising
limits, measure in the 0.5 vCPU / 4 GB container on the VM with the API,
Postgres and a nightly `group-only` run present: cold and warm calls for a
short synthetic draft and a batch of long ones, peak RSS, and that the child
exits after the idle window.

## Writing dimensions

The embedding worker also maintains `atlas_dimension_axes`. Each pass it embeds
dimension pairs without vectors for the current model (4 pairs per call) and
recomputes, in Rust, the axes whose pairs changed (fingerprint:
`atlas_dimension_pairs_hash`). Editing a sentence clears its vectors (trigger),
so the API stops serving that axis until it is rebuilt, usually within a poll.

```sql
-- A new dimension: inserted as draft (not served), embedded and computed automatically.
INSERT INTO atlas_dimensions (id, label, family, tags, display, description, status, orthogonal_to, position)
VALUES ('gratitude', 'Gratitude', 'emotion', ARRAY['positive'], 'detail',
        'Thankfulness towards someone.', 'draft', NULL, 60);
INSERT INTO atlas_dimension_pairs (dimension_id, purpose, position, clear_text, neutral_text) VALUES
  ('gratitude', 'build', 1, '…clear sentence…', '…neutral twin…'),
  ('gratitude', 'validation', 1, '…', '…');
-- Check validation_wins/validation_pairs and the scale, then publish it:
SELECT * FROM atlas_dimension_axes WHERE dimension_id = 'gratitude';
UPDATE atlas_dimensions SET status = 'exploratory' WHERE id = 'gratitude';
-- 'active' (tier "validated") once it passes a blind check; 'retired' hides it.
-- Placement: display = 'preview' (compact views) or 'detail'.
UPDATE atlas_dimensions SET display = 'preview' WHERE id = 'gratitude';
```

Use at least 3 build and 3 validation pairs on different topics. Neutral twins
should differ only by the quality; "hard negatives" (same emotional tone,
without the quality) make an axis more specific. `orthogonal_to` removes
another dimension's direction (used to clean axes from the emotional load).
Degenerate definitions are logged and skipped until edited. Playground tools:
`playground/pipeline/atlas/dimension_candidates.py`,
`dimension_paragraphs.py` and `dimension_round2.py` (blind check).

### Improving a dimension's pairs

What rounds 4 and 5 showed: an axis built from 3-5 pairs depends a lot on the
sentences chosen (two such sets share about 8 of their top 20 entries); 16 or
more pairs make it stable, and adding pairs beyond that mostly removes luck.
What matters most is the neutral side: keep the subject and vary the way of
writing about it (the bare fact, an analysis, an open question, a short plan,
the decided version, the person only in passing...). A neutral side that is
always the same other mode turns the axis into "not that mode" (planning
against reports of the same plan done measured "not a story").

1. Write 16 build and 6 validation pairs per dimension in a seed module
   (`playground/pipeline/atlas/dimension_pairs_round5.py` is the model): mostly
   short, some 60-90 word paragraphs and lists, few implicit pairs. Synthetic
   text only, generic names and situations.
2. Export the served pairs with texts and vectors:
   `SELECT json_agg(json_build_object('d', p.dimension_id, 'status', d.status,
   'kind', d.kind, 'orth', d.orthogonal_to, 'purpose', p.purpose, 'pos',
   p.position, 'clear_text', p.clear_text, 'neutral_text', p.neutral_text,
   'c', p.clear_embedding, 'n', p.neutral_embedding)) FROM atlas_dimension_pairs p
   JOIN atlas_dimensions d ON d.id = p.dimension_id WHERE d.status <> 'retired'`.
3. `dimension_pairs_eval.py <export> <pairs.json> --sets <module>` compares the
   served pairs, the candidates and both together against blind ratings of 50
   entries and picks one per dimension; `--holdout` then checks the choice once
   on 40 other rated entries. Ratings live in the gitignored output directory;
   a dimension without ratings must be rated blind first. For dimensions with
   few strong cases among random entries, rate extra entries drawn by theme
   words (never by axis scores) and choose with `--pooled` on all ratings.
4. `dimension_pairs_migration.py <export> --sets <module> --add ... --replace ...
   --name <migration> --comment ...` writes the migration (add = keep the
   served pairs, replace = candidates only, with a down migration restoring the
   served ones). It refuses any sentence matching the private blocklist in the
   output directory, so names and details from real entries never reach the
   repository.
5. Deploy: the API applies the migration, the worker embeds the pairs and
   rebuilds the axes. A dimension is withdrawn from the API until its axis
   matches its pairs again (a few minutes).

## Hosted titles and summaries

After grouping, run `bash run-hosted-descriptions.sh <user-uuid>` on the VM.
This uses the deployed API image and its existing OpenAI configuration, checks
AI acceptance again before sending each request, and logs usage and estimated
cost without storing the source excerpts or full response in LLM call logs.
It fills missing descriptions without re-embedding or regrouping traces.
The separate offline description model is not required for this path.

The same helper with `--pending-domains` names up to eight pending accounts'
domain batches per run. Install the hosted line from
[`writing-atlas.crontab.example`](../cron/production/writing-atlas.crontab.example)
after updating both the grouping worker and API images. Older snapshots
get domains on the next grouping pass using their existing embeddings.

## Passages and episodes

The embedding worker saves each finalized trace's passages with its vector
(`embed_passages` operation) and, when no vector is missing, backfills passages
for older traces: `passages backfilled=… drifted=…` per batch. `drifted` counts
traces whose recomputed vector differs from the stored one (cosine < 0.9999):
it should stay 0; a nonzero count means the model or its inputs changed. The
stored vector is never replaced by the backfill. Calls carry at most 24,000
characters (at least one trace); a trace's passages cover its first 20,000
characters, so one call stays far below `WRITING_ATLAS_EMBED_TIMEOUT_SECONDS`.

The `--group-only` run computes episodes after the Atlas, for users whose
passages changed and are complete (`episode_users=…`). It needs no embedding
model (only the worker's Python and `igraph`), clusters at most 6,000 passages
per user per run, and only the open window once episodes are sealed. A
per-user failure is logged and retried next run. To recompute a user from
scratch:

```sql
UPDATE atlas_episode_state SET computed_revision = NULL, sealed_before = NULL,
    sealed_fingerprint = NULL WHERE user_id = '<uuid>';
```

`run-hosted-descriptions.sh` also names pending episodes (six per request,
counted in the same daily Atlas description limit), for one user or, with
`--pending-domains`, up to 48 pending episodes across accounts.

Rollout: deploy the API (it applies the migration), then the worker image
(`episodes.py` is new), and recreate the embedding worker. Rollback: older
binaries ignore the new tables; `down.sql` drops them.

## Optional pgvector for Related traces

Only `GET /traces/:id/related` uses pgvector. It casts the existing `real[]`
values in an exact cosine query; do not rewrite the column, rebuild
embeddings, or add an approximate index. Application startup and the other
Atlas features do not require the extension.

For local Docker Compose, use the PG17 override alongside the existing base
configuration and keep the same project and volumes. After checking the
running DB major version, enable the extension in the application's database:

```sh
docker compose -f docker-compose.yml -f ops/writing-atlas/pgvector.dev.compose.yml up -d postgres_db
docker compose -f docker-compose.yml -f ops/writing-atlas/pgvector.dev.compose.yml exec -T postgres_db \
  psql -U postgres -d postgres -v ON_ERROR_STOP=1 < ops/writing-atlas/enable-pgvector.sql
```

Production currently uses PostgreSQL 15. Provision the extension with that
major version and a compatible OS base, keeping the existing data volume.
Verify a fresh backup and test the image against a restored copy before
changing the live DB container. Enable the extension in the application
database after provisioning. This is an explicit ops step, not an API startup
migration.

Done on 2026-11-29: the production `db` service runs
`pgvector/pgvector:pg15-trixie` (PostgreSQL 15.20, Debian trixie, glibc 2.41,
the same OS base as the previous `postgres:15`, so collations are unchanged)
on the existing `/mnt/sdb/data` volume, with `vector` 0.8.7. The VM keeps the
previous compose file as `docker-compose.yml.pre-pgvector` and the
`postgres:15` image as a rollback. Restore dumps taken since then into a
pgvector-enabled PostgreSQL 15 image: they contain `CREATE EXTENSION vector`,
which plain `postgres:15` cannot load.

## Optional offline titles and summaries

The grouping job publishes usable groups even without a description model.
To enrich them, download the following pinned CPU model into a separate
readable host directory. This download is only for the public model, not for
inference or journal uploads:

```sh
HF_HUB_DISABLE_TELEMETRY=1 HF_HUB_DISABLE_IMPLICIT_TOKEN=1 hf download \
  Qwen/Qwen3-0.6B config.json generation_config.json model.safetensors tokenizer.json tokenizer_config.json \
  --revision c1899de289a04d12100db370d81485cdf75e47ca \
  --local-dir /srv/hupo/models/qwen3-0.6b-c1899de
```

Set `WRITING_ATLAS_ENRICHMENT_MODEL_PATH` to that directory and add the third
Compose file:

```sh
docker compose -p mathieu -f prod-docker-compose.yml \
  -f ops/writing-atlas/compose.yml -f ops/writing-atlas/enrichment.compose.yml \
  run --rm --no-deps -T writing-atlas
```

This runs the same image in `--enrich` mode. It shares the CPU/memory limits,
time budget, and database lock with the grouping job, but never loads the
embedding model. Run it after the grouping job (or in a later cron slot), not
concurrently. It saves each valid description separately, considers at most
24 groups per run, and leaves keyword labels in place if generation is
unavailable or produces an invalid response. Benchmark its peak memory
separately before enabling it on the shared production VM.
