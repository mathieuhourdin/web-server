use std::{env, time::Duration};

use anyhow::{ensure, Context, Result};
use diesel::{r2d2::ConnectionManager, Connection, PgConnection};
use uuid::Uuid;
use web_server::{db, entities_v2::derived_context::writing_atlas::hosted};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    const USAGE: &str = "usage: describe_writing_atlas USER_UUID|--pending-domains|--compare";
    let mut args = env::args().skip(1);
    let target = args.next().context(USAGE)?;
    ensure!(args.next().is_none(), "{USAGE}");
    if target == "--compare" {
        let excerpt_data = serde_json::from_reader(std::io::stdin())
            .map_err(|_| anyhow::anyhow!("Invalid comparison input"))?;
        println!("{}", hosted::compare_once(excerpt_data).await?);
        return Ok(());
    }
    let user_id = if target == "--pending-domains" {
        None
    } else {
        Some(Uuid::parse_str(&target).context("invalid target UUID")?)
    };
    let seconds = env::var("WRITING_ATLAS_BUDGET_SECONDS")
        .unwrap_or_else(|_| "600".into())
        .parse::<u64>()
        .context("invalid writing atlas budget")?;
    ensure!(
        (1..=3600).contains(&seconds),
        "writing atlas budget must be 1–3600 seconds"
    );
    let url = env::var("DATABASE_URL").context("DATABASE_URL must be configured")?;
    let mut conn = PgConnection::establish(&url)
        .map_err(|_| anyhow::anyhow!("could not connect to the writing atlas database"))?;
    let pool = db::DbPool::builder()
        .max_size(2)
        .build(ConnectionManager::new(url))?;
    db::init_global_pool(pool.clone());
    hosted::run(&mut conn, &pool, user_id, Duration::from_secs(seconds)).await
}
