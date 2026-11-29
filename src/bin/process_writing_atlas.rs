use std::{env, path::PathBuf, time::Duration};

use anyhow::{bail, ensure, Context, Result};
use diesel::{Connection, PgConnection};
use web_server::entities_v2::derived_context::writing_atlas::{
    embedding_worker::{self, WorkerConfig},
    processor::{self, Mode, Options},
};

const USAGE: &str = "usage: process_writing_atlas [--enrich | --group-only | --embedding-worker]";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let flag = args.next();
    ensure!(args.next().is_none(), USAGE);
    let (mode, persistent) = match flag.as_deref() {
        None => (Mode::Legacy, false),
        Some("--enrich") => (Mode::Enrich, false),
        Some("--group-only") => (Mode::GroupOnly, false),
        Some("--embedding-worker") => (Mode::Legacy, true),
        Some(_) => bail!(USAGE),
    };
    let seconds = env::var("WRITING_ATLAS_BUDGET_SECONDS")
        .unwrap_or_else(|_| "600".into())
        .parse::<u64>()
        .context("invalid writing atlas budget")?;
    ensure!(
        (1..=3600).contains(&seconds),
        "writing atlas budget must be 1–3600 seconds"
    );
    let options = Options {
        budget: Duration::from_secs(seconds),
        python: setting("WRITING_ATLAS_PYTHON", "/opt/atlas/bin/python"),
        script: setting("WRITING_ATLAS_SCRIPT", "/opt/writing-atlas/worker.py"),
        model_dir: if mode == Mode::Enrich {
            setting(
                "WRITING_ATLAS_ENRICHMENT_MODEL_DIR",
                "/models/atlas-summary",
            )
        } else {
            setting("WRITING_ATLAS_MODEL_DIR", "/models/bge-m3")
        },
        mode,
    };
    let url = env::var("DATABASE_URL").context("DATABASE_URL must be configured")?;
    let mut conn = PgConnection::establish(&url)
        .map_err(|_| anyhow::anyhow!("could not connect to the writing atlas database"))?;
    if persistent {
        let defaults = WorkerConfig::default();
        let config = WorkerConfig {
            poll: seconds_setting("WRITING_ATLAS_POLL_SECONDS", defaults.poll, 1..=600)?,
            idle_unload: seconds_setting(
                "WRITING_ATLAS_IDLE_UNLOAD_SECONDS",
                defaults.idle_unload,
                30..=6 * 3600,
            )?,
            call_timeout: seconds_setting(
                "WRITING_ATLAS_EMBED_TIMEOUT_SECONDS",
                defaults.call_timeout,
                10..=3600,
            )?,
        };
        return embedding_worker::run(&mut conn, &options, &config).await;
    }
    processor::run(&mut conn, &options).await
}

fn setting(name: &str, default: &str) -> PathBuf {
    env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default))
}

fn seconds_setting(
    name: &str,
    default: Duration,
    range: std::ops::RangeInclusive<u64>,
) -> Result<Duration> {
    let Ok(value) = env::var(name) else {
        return Ok(default);
    };
    let seconds: u64 = value.parse().with_context(|| format!("invalid {name}"))?;
    ensure!(range.contains(&seconds), "{name} out of range");
    Ok(Duration::from_secs(seconds))
}
