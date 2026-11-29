# Long-term pipeline playground

This local-only experiment runner reuses the production trace extraction,
summary, context, element, and landmark pipeline. It never starts Axum, WAL
workers, or normal development PostgreSQL. Private datasets, generated raw
artifacts, model-call payloads, reports, and dumps are under `generated/` and
are gitignored.

Start the isolated PostgreSQL 17 service (container/volume are dedicated and
the port binds only to localhost):

```sh
cp playground/pipeline/.env.example playground/pipeline/.env
# edit its password
set -a; source playground/pipeline/.env; set +a
docker compose --env-file playground/pipeline/.env -f playground/pipeline/docker-compose.yml up -d
cargo run --bin pipeline_playground -- validate
cargo run --bin pipeline_playground -- init
```

Every lifecycle, checkpoint and branch command rejects a `DATABASE_URL` whose
database is not named `pipeline_*`. The runner sets `PIPELINE_PLAYGROUND_MODE=1`.
This retains and audits persisted local mentor feedback/messages, but suppresses
daily recap outbound-email scheduling and weekly push dispatch; the synthetic
user has `.invalid` email and email notifications disabled as a second guard.

## Dataset contract and commands

Download the authenticated all-traces export from
`GET /me/traces/export?format=json` (optional `from`/`to` dates). It includes
journal metadata and stable trace IDs, dates, content, versions, status and
types. Keep the export outside this worktree if preferred.

```sh
cargo run --bin pipeline_playground -- import --dataset /private/traces.json
cargo run --bin pipeline_playground -- run
# Or run autonomously until the queue is empty, checkpointing each analysis:
cargo run --bin pipeline_playground -- run-all
# Bound a trial while tuning prompts:
cargo run --bin pipeline_playground -- run-all --max 20
cargo run --bin pipeline_playground -- report
```

`import` applies embedded migrations, creates a synthetic valid human/service
mentor pair and journals, preserves journal and trace IDs plus metadata, then
creates/plans a normal lens queue. It rejects encrypted traces because the
server analysis pipeline cannot decrypt them. `run` uses the production
`run_lens_one` queue primitive, requires the new head to be `COMPLETED`, then
writes `generated/analyses/<id>/raw.json` and `manifest.json`. Raw artifacts
contain the persisted analysis/lens/inputs/elements/landmarks/summaries/mirrors/references,
local mentor feedback, and `llm_calls` (including model, prompt and
request/response fields when available).

`run` performs one queue step and exits successfully when there is no work.
`run-all` repeats that same atomic step until the queue is empty (or `--max N`
is reached), so every analysis still gets its own artifact and database dump.

Source assets are not exported by the all-traces JSON contract. The importer
therefore clears `content_image_asset_id`: it preserves all text and
analysis-relevant metadata, but cannot replay private image bytes or retain a
dangling asset foreign key.

With the default `PIPELINE_PLAYGROUND_CHECKPOINT=every`, each successful run
also makes a compressed custom-format pg_dump and records its path, size and
SHA-256 in the manifest. Full snapshots after every analysis grow O(n²); dumps
are never deleted automatically. Use `checkpoint [label]` for another manual
dump. `PIPELINE_PLAYGROUND_CHECKPOINT=never` is possible only for disposable
experiments and removes the exact checkpoint guarantee.

## Branches

One restored PostgreSQL database is one branch. A checkpoint represents state
after that manifest's completed analysis. Create a non-destructive branch:

```sh
cargo run --bin pipeline_playground -- branch \
  --from playground/pipeline/generated/dumps/<checkpoint>.dump \
  --database pipeline_prompt_variant
DATABASE_URL=postgres://pipeline:...@127.0.0.1:54321/pipeline_prompt_variant \
  cargo run --bin pipeline_playground -- run --lens <lens-id>
```

The command creates the target only if absent, then uses `pg_restore`; it never
overwrites an existing branch. `pg_dump`, `pg_restore`, and `psql` must be on
PATH. No private dataset is committed or copied by the tool.

## Writing atlas (standalone, offline)

The atlas tests semantic neighborhoods across journals without replaying the
production pipeline or connecting to Postgres. It takes the JSON export above,
selects nonblank finalized traces with plaintext, and embeds their title and
body using the multilingual BGE-M3 model. Long texts are split near paragraph
boundaries where possible and pooled into one normalized vector per trace.

From the repository root, install dependencies and download the pinned public
weights once (about 2.3 GB). Neither command takes the export as input.

```sh
atlas=playground/pipeline/generated/atlas
python3.12 -m venv "$atlas/.venv"
"$atlas/.venv/bin/python" -m pip install -r playground/pipeline/atlas/requirements.txt
HF_HUB_DISABLE_TELEMETRY=1 HF_HUB_DISABLE_IMPLICIT_TOKEN=1 "$atlas/.venv/bin/hf" download \
  BAAI/bge-m3 config.json config_sentence_transformers.json modules.json \
  sentence_bert_config.json 1_Pooling/config.json tokenizer.json tokenizer_config.json \
  special_tokens_map.json sentencepiece.bpe.model pytorch_model.bin \
  --revision 5617a9f61b028005a4858fdac845db406aefb181 --local-dir "$atlas/bge-m3-5617a9f"
```

Run offline. The default uses Metal on a Mac when available, then CUDA or CPU.
Add `--limit 16` for a spaced sample, or `--device cpu` to force CPU.

```sh
"$atlas/.venv/bin/python" -B playground/pipeline/atlas/atlas.py /private/traces.json
```

Open `generated/atlas/full/report.html` in a browser (or `sample/report.html`
for a limited run). The report compares HDBSCAN on the full embeddings and on
a centered, reduced PCA space. It shows group sizes, representative traces,
distinctive words, recurrence by month, and nearest neighbors (always in the
original embedding space). Private `results.json`
contains the assignments; `embeddings.npz` caches the expensive step across
runs. Both contain derived personal data and stay in the gitignored output
directory. Use a single runner at a time when writing to this shared cache.

### Offline Atlas projection map

Build an interactive map using the saved groups and existing vectors:

```sh
"$atlas/.venv/bin/python" -B playground/pipeline/atlas/explore.py /private/traces.json
```

Open `generated/atlas/explorer/index.html` directly in your browser. Select
three group centers to define a plane in the original embedding space. A
and B set the horizontal axis; C gives the second direction. The map uses
orthogonal projection and one scale on both axes.

Show the selected groups’ traces, all traces, or the group centers. Fainter
dots are farther from the plane; use the slider to filter them out. Click a
dot to see its excerpt or group details and its distance from the plane.
Set an inclusive From/To range to filter traces by their finalized date.
The date range does not change the plane, anchor positions, or map scale.

The output is self-contained and gitignored but contains private excerpts:
don't publish or share it. The explorer makes no requests, doesn't load an
embedding model, and doesn't change the saved groups or vector cache. It
stores the dot products needed for projection, not the full embeddings.
Pass `--variant 1` to try another saved variant or `--results <path>` to
use a different saved result for the same export. A variant needs at least
three groups.
