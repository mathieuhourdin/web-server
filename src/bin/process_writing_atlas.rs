use std::{env, path::PathBuf, time::Duration};

use anyhow::{ensure, Context, Result};
use diesel::{Connection, PgConnection};
use web_server::entities_v2::derived_context::writing_atlas::processor::{self, Options};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next();
    ensure!(
        args.next().is_none() && mode.as_deref().is_none_or(|arg| arg == "--enrich"),
        "usage: process_writing_atlas [--enrich]"
    );
    let enrich = mode.is_some();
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
        model_dir: if enrich {
            setting(
                "WRITING_ATLAS_ENRICHMENT_MODEL_DIR",
                "/models/atlas-summary",
            )
        } else {
            setting("WRITING_ATLAS_MODEL_DIR", "/models/bge-m3")
        },
        enrich,
    };
    let url = env::var("DATABASE_URL").context("DATABASE_URL must be configured")?;
    let mut conn = PgConnection::establish(&url)
        .map_err(|_| anyhow::anyhow!("could not connect to the writing atlas database"))?;
    processor::run(&mut conn, &options).await
}

fn setting(name: &str, default: &str) -> PathBuf {
    env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default))
}
