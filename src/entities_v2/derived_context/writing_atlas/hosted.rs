use std::time::Duration;

use anyhow::{ensure, Result};
use diesel::{connection::SimpleConnection, PgConnection};
use serde_json::{json, Value};
use tokio::time::{timeout_at, Instant};
use uuid::Uuid;

use crate::{
    db::DbPool,
    entities_v2::{
        platform_infra::ai_usage_guard::{
            ensure_ai_usage_allowed, AiUsageKind, ATLAS_DESCRIPTION_CALL_NAME,
        },
        user::User,
    },
    openai_handler::{gpt_responses_handler::GptReasoningEffort, GptRequestConfig},
};

use super::{
    model::AtlasDescription,
    persist::{self, DescriptionInput},
};

pub const DESCRIPTION_MODEL: &str = "gpt-6-luna";
const EXCERPT_LIMIT: usize = 1_400;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);

async fn describe(
    inputs: &[DescriptionInput],
    user_id: Option<Uuid>,
) -> Result<Option<AtlasDescription>> {
    ensure!(
        (1..=4).contains(&inputs.len()),
        "Expected 1–4 representative excerpts"
    );
    ensure!(
        inputs
            .iter()
            .all(|row| row.title.chars().count() <= 256
                && row.excerpt.chars().count() <= EXCERPT_LIMIT),
        "Atlas excerpt exceeds its budget"
    );
    let source = serde_json::to_string(inputs)?;
    let mut request = GptRequestConfig::new(
        DESCRIPTION_MODEL.to_owned(),
        include_str!("description_system.md"),
        format!("Representative notes in chronological order (JSON source data):\n{source}"),
        Some(json!({
            "type": "object", "additionalProperties": false,
            "properties": {"title": {"type": "string"}, "summary": {"type": "string"}},
            "required": ["title", "summary"]
        })),
        None,
    )
    .with_display_name(ATLAS_DESCRIPTION_CALL_NAME)
    .with_reasoning_effort(GptReasoningEffort::Low)
    .with_metadata_only(800);
    if let Some(user_id) = user_id {
        request = request.with_user_id(user_id);
    }
    let description = request
        .execute::<AtlasDescription>()
        .await
        .map_err(|err| anyhow::anyhow!("Atlas description: {}", err.message))?;
    Ok(description.normalized())
}

/// Playground only. Never requires a database or records a user's prompts.
pub async fn compare_once(excerpts: Value) -> Result<Value> {
    let inputs: Vec<DescriptionInput> = serde_json::from_value(excerpts)
        .map_err(|_| anyhow::anyhow!("Invalid comparison input"))?;
    let result = tokio::time::timeout(REQUEST_TIMEOUT, describe(&inputs, None)).await??;
    Ok(json!({"model": DESCRIPTION_MODEL, "description": result}))
}

/// Run one bounded, account-scoped hosted description pass. Never embeds traces.
pub async fn run(
    conn: &mut PgConnection,
    pool: &DbPool,
    user_id: Uuid,
    budget: Duration,
) -> Result<()> {
    conn.batch_execute("SET statement_timeout = '10s'; SET lock_timeout = '3s';")?;
    if !persist::try_claim_run(conn)? {
        anyhow::bail!("another atlas worker is active");
    }
    let deadline = Instant::now() + budget;
    let mut described = 0;
    let mut deferred = 0;
    for job in persist::pending_descriptions(
        conn,
        Some(user_id),
        AiUsageKind::WritingAtlasDescription.daily_limit(),
    )? {
        if Instant::now() >= deadline {
            break;
        }
        let user = User::find(&user_id, pool)
            .map_err(|err| anyhow::anyhow!("Atlas user lookup failed ({})", err.status_code))?;
        if !user.allows_ai_features() {
            break;
        }
        ensure_ai_usage_allowed(&user, None, AiUsageKind::WritingAtlasDescription, pool)
            .map_err(|err| anyhow::anyhow!("Atlas AI usage check: {}", err.message))?;
        // Recheck consent, snapshot identity, and source eligibility just before egress.
        let inputs = persist::description_inputs(conn, &job)?;
        if inputs.is_empty() || inputs.len() != job.representative_trace_ids.len() {
            continue;
        }
        let call_deadline = deadline.min(Instant::now() + REQUEST_TIMEOUT);
        let result = timeout_at(call_deadline, describe(&inputs, Some(user_id))).await;
        let description = match result {
            Ok(result) => result?,
            Err(_) if Instant::now() >= deadline => break,
            Err(_) => anyhow::bail!("Atlas description provider request timed out"),
        };
        // The save is bound to the original snapshot and enrollment generation.
        if persist::save_description(conn, &job, description.as_ref())? {
            if description.is_some() {
                described += 1;
            } else {
                deferred += 1;
            }
        }
    }
    eprintln!(
        "writing atlas OpenAI enrichment: described={described} deferred={deferred} budget_exhausted={}",
        Instant::now() >= deadline
    );
    Ok(())
}
