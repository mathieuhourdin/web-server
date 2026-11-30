//! Persistent embedding runner (`process_writing_atlas --embedding-worker`).
//!
//! One Rust process polls Postgres; a single Python/BGE-M3 child is started on
//! the first eligible batch, shared by draft, thread-summary and finalized work,
//! and stopped after an idle window. Saves only write durable rows, so a missed
//! poll or a restart loses nothing: an expired lease makes unfinished work due.

use std::{collections::HashSet, time::Duration};

use anyhow::{bail, Context, Result};
use chrono::Utc;
use diesel::{connection::SimpleConnection, PgConnection};
use tokio::time::{sleep, timeout, Instant};

use super::{
    dimensions, persist,
    processor::{ensure_embeddings, worker, ComputeWorker, Options, EMBEDDING_BATCH},
    sources::{self, Claim, EmbedRow, Kind},
};

pub struct WorkerConfig {
    /// Idle polling interval of the inexpensive Rust loop.
    pub poll: Duration,
    /// Keep the model warm this long after the last batch (longer than the
    /// draft cooldown, so an ongoing writing session reuses it).
    pub idle_unload: Duration,
    /// Deadline of one `embed` call; a timed-out child is killed.
    pub call_timeout: Duration,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            poll: Duration::from_secs(20),
            idle_unload: Duration::from_secs(15 * 60),
            call_timeout: Duration::from_secs(300),
        }
    }
}

/// Seconds before an unfinished finalized-trace batch of one user is retried.
const FINALIZED_RETRY_SECONDS: i32 = 15 * 60;
/// Pause after a failed dimension-pair embedding, so a bad sentence never hot-loops.
const DIMENSION_RETRY: Duration = Duration::from_secs(15 * 60);

pub(super) struct Model {
    compute: Option<ComputeWorker>,
    last_used: Instant,
    /// Pair hashes of degenerate dimension definitions, not retried until edited.
    skipped_axes: HashSet<String>,
    dimensions_paused_until: Option<Instant>,
}

impl Model {
    pub(super) fn new() -> Self {
        Self {
            compute: None,
            last_used: Instant::now(),
            skipped_axes: HashSet::new(),
            dimensions_paused_until: None,
        }
    }
}

pub async fn run(conn: &mut PgConnection, opts: &Options, cfg: &WorkerConfig) -> Result<()> {
    conn.batch_execute("SET statement_timeout = '10s'; SET lock_timeout = '3s';")?;
    // Session lock for the process lifetime; deliberately not the run lock, so
    // nightly grouping and naming keep running beside this worker.
    if !persist::try_claim_embedding_owner(conn)? {
        bail!("another process owns the writing atlas embedding model");
    }
    eprintln!("writing atlas embedding worker: started");
    let mut model = Model::new();
    loop {
        let worked = pass(conn, opts, cfg, &mut model).await?;
        if worked {
            model.last_used = Instant::now();
            continue;
        }
        if model.compute.is_some() && model.last_used.elapsed() >= cfg.idle_unload {
            if let Some(compute) = model.compute.take() {
                compute.finish().await;
                eprintln!("writing atlas embedding worker: model unloaded after idle window");
            }
        }
        sleep(cfg.poll).await;
    }
}

/// One scheduling round: dimension maintenance (rare, a few short
/// sentences), a batch of draft/thread work, then a batch of finalized gap
/// work. Alternating keeps continuous drafting from starving the backlog,
/// while first drafts and summaries never wait behind a bulk backfill.
pub(super) async fn pass(
    conn: &mut PgConnection,
    opts: &Options,
    cfg: &WorkerConfig,
    model: &mut Model,
) -> Result<bool> {
    let d = dimension_batch(conn, opts, cfg, model).await?;
    let a = source_batch(conn, opts, cfg, model).await?;
    let b = finalized_batch(conn, opts, cfg, model).await?;
    Ok(d || a || b)
}

/// Embeds dimension pairs that lack vectors for the current model, then
/// recomputes the axes whose pairs changed. Axis math needs no model.
async fn dimension_batch(
    conn: &mut PgConnection,
    opts: &Options,
    cfg: &WorkerConfig,
    model: &mut Model,
) -> Result<bool> {
    let mut worked = false;
    let paused = model
        .dimensions_paused_until
        .is_some_and(|until| Instant::now() < until);
    let pairs = if paused {
        Vec::new()
    } else {
        dimensions::pending_pairs(conn, dimensions::PAIR_BATCH)?
    };
    if !pairs.is_empty() {
        worked = true;
        let rows: Vec<_> = pairs
            .iter()
            .flat_map(|p| [&p.clear_text, &p.neutral_text])
            .map(|text| EmbedRow {
                title: "",
                content: text,
            })
            .collect();
        match embed(model, opts, cfg, &rows, "dimension-pairs").await {
            Ok(vectors) => {
                let mut vectors = vectors.into_iter();
                let mut saved = 0;
                for pair in &pairs {
                    let (Some(clear), Some(neutral)) = (vectors.next(), vectors.next()) else {
                        break;
                    };
                    saved += usize::from(dimensions::save_pair(conn, pair, clear, neutral)?);
                }
                eprintln!(
                    "writing atlas dimensions: pairs embedded={saved}/{}",
                    pairs.len()
                );
            }
            Err(error) => {
                eprintln!("writing atlas dimensions: pair embedding failed: {error:#}");
                model.dimensions_paused_until = Some(Instant::now() + DIMENSION_RETRY);
            }
        }
    }
    worked |= dimensions::recompute_axes(conn, &mut model.skipped_axes)? > 0;
    Ok(worked)
}

async fn source_batch(
    conn: &mut PgConnection,
    opts: &Options,
    cfg: &WorkerConfig,
    model: &mut Model,
) -> Result<bool> {
    let now = Utc::now();
    let lease = (cfg.call_timeout.as_secs() + 120).min(i32::MAX as u64) as i32;
    let claims = sources::claim(conn, now, EMBEDDING_BATCH, lease)?;
    if claims.is_empty() {
        return Ok(false);
    }
    let max_wait_ms = claims
        .iter()
        .filter_map(|c| c.due_at)
        .map(|due| (now - due).num_milliseconds().max(0))
        .max()
        .unwrap_or(0);
    let recovered = claims.iter().filter(|c| c.recovered).count();
    let inputs = sources::load(conn, &claims)?;
    let mut work: Vec<(&Claim, &sources::Input)> = Vec::new();
    let mut skipped = 0;
    for claim in &claims {
        match inputs.iter().find(|input| input.id == claim.id) {
            Some(input) if !input.current => work.push((claim, input)),
            // Ineligible now, or unchanged canonical input: no inference.
            _ => {
                sources::release(conn, claim)?;
                skipped += 1;
            }
        }
    }
    let mut saved = 0;
    let mut failed = 0;
    if !work.is_empty() {
        let rows: Vec<_> = work
            .iter()
            .map(|(_, input)| EmbedRow {
                title: &input.title,
                content: &input.body,
            })
            .collect();
        let kinds = summarize_kinds(work.iter().map(|(claim, _)| claim.kind()));
        match embed(model, opts, cfg, &rows, &kinds).await {
            Ok(vectors) => {
                let now = Utc::now();
                for ((claim, input), vector) in work.iter().zip(vectors) {
                    // A short transaction per row; no lock is held during inference.
                    if sources::save(conn, claim, input, vector, now)? {
                        saved += 1;
                    }
                }
            }
            Err(error) => {
                eprintln!("writing atlas embedding worker: {kinds} batch failed: {error:#}");
                let now = Utc::now();
                for (claim, _) in &work {
                    sources::fail(conn, claim, now)?;
                }
                failed = work.len();
            }
        }
    }
    eprintln!(
        "writing atlas embedding worker: sources claimed={} saved={saved} discarded={} skipped={skipped} failed={failed} recovered={recovered} max_queue_wait_ms={max_wait_ms}",
        claims.len(),
        work.len() - saved - failed,
    );
    Ok(true)
}

async fn finalized_batch(
    conn: &mut PgConnection,
    opts: &Options,
    cfg: &WorkerConfig,
    model: &mut Model,
) -> Result<bool> {
    let Some(job) = persist::next_embedding_job(conn)? else {
        return Ok(false);
    };
    let traces = persist::missing(conn, &job, EMBEDDING_BATCH)?;
    if traces.is_empty() {
        return Ok(false);
    }
    let rows: Vec<_> = traces
        .iter()
        .map(|t| EmbedRow {
            title: &t.title,
            content: &t.content,
        })
        .collect();
    match embed(model, opts, cfg, &rows, "finalized").await {
        Ok(vectors) => {
            // Marks the Atlas dirty; the nightly group-only run picks it up.
            let saved = persist::save_embeddings(conn, &job, &traces, vectors)?;
            eprintln!(
                "writing atlas embedding worker: finalized claimed={} saved={saved}",
                traces.len()
            );
        }
        Err(error) => {
            eprintln!("writing atlas embedding worker: finalized batch failed: {error:#}");
            persist::defer_embedding_job(conn, &job, FINALIZED_RETRY_SECONDS)?;
        }
    }
    Ok(true)
}

/// Calls the warm child (starting it lazily), with a deadline. Any failure
/// kills the child so the next batch starts from a clean process.
async fn embed(
    model: &mut Model,
    opts: &Options,
    cfg: &WorkerConfig,
    rows: &[EmbedRow<'_>],
    kinds: &str,
) -> Result<Vec<Vec<f32>>> {
    let cold = model.compute.is_none();
    let started = Instant::now();
    let result = async {
        let compute = worker(&mut model.compute, opts)?;
        let vectors: Vec<Vec<f32>> = timeout(cfg.call_timeout, compute.call("embed", rows))
            .await
            .context("embedding call timed out")??;
        ensure_embeddings(&vectors, rows.len())?;
        Ok(vectors)
    }
    .await;
    let peak = model
        .compute
        .as_ref()
        .and_then(ComputeWorker::peak_rss_kb)
        .map_or_else(|| "n/a".into(), |kb| kb.to_string());
    eprintln!(
        "writing atlas embedding worker: embed kinds={kinds} batch={} cold={cold} elapsed_ms={} child_peak_rss_kb={peak}",
        rows.len(),
        started.elapsed().as_millis(),
    );
    if result.is_err() {
        model.compute.take();
    }
    result
}

fn summarize_kinds(kinds: impl Iterator<Item = Kind>) -> String {
    let (mut drafts, mut threads) = (0, 0);
    for kind in kinds {
        match kind {
            Kind::Draft => drafts += 1,
            Kind::Thread => threads += 1,
        }
    }
    format!("draft:{drafts},thread:{threads}")
}

#[cfg(test)]
#[path = "embedding_worker_tests.rs"]
mod tests;
