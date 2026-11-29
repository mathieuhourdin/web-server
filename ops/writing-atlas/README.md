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

`cloudbuild.yml` builds versioned API and atlas images. Submit a clean archive
of the intended release commit containing `Cargo.toml`, `Cargo.lock`,
`Dockerfile.prod`, `src/`, `migrations/`, `doc/`, `public/`,
`ops/writing-atlas/` and `workers/writing_atlas/`. Never upload the working
tree with journal exports or local configuration.

On the VM, the pilot directory contains the two Compose files and helper
scripts. `fetch-models.sh` downloads and verifies the public weights.
Pull the versioned worker image and tag it `hupo-writing-atlas:local` for the
Compose file. The `smoke-pilot.sh embed` and `smoke-pilot.sh describe` commands
use synthetic input, no network and no database, and report peak memory.

`deploy-api-pilot.sh <versioned-tag>` replaces only the API container and
keeps the preceding image as a local rollback. After the user opens Atlas with AI enabled,
`run-pilot.sh group` runs a bounded grouping pass and `run-pilot.sh enrich`
processes pending descriptions. Each helper uses the existing Compose network;
the DB connection string is inherited from the API without writing a second
copy to disk. These commands do not install cron entries.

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
