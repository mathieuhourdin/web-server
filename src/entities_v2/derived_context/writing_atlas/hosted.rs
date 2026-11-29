use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use anyhow::{ensure, Result};
use diesel::{connection::SimpleConnection, PgConnection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::time::{timeout_at, Instant};
use uuid::Uuid;

use crate::{
    db::DbPool,
    entities_v2::{
        platform_infra::ai_usage_guard::{
            ensure_ai_usage_allowed, AiUsageKind, ATLAS_DESCRIPTION_CALL_NAME,
            ATLAS_DOMAIN_DESCRIPTION_CALL_NAME,
        },
        user::User,
    },
    openai_handler::{gpt_responses_handler::GptReasoningEffort, GptRequestConfig},
};

use super::{
    model::{AtlasDescription, AtlasDomain},
    persist::{self, DescriptionInput},
};

pub const DESCRIPTION_MODEL: &str = "gpt-6-luna";
const EXCERPT_LIMIT: usize = 1_400;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);
const DOMAIN_BATCH_LIMIT: i64 = 8;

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

#[derive(Serialize)]
struct DomainNamingInput<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    existing_title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    evidence: Option<DomainEvidence<'a>>,
}

#[derive(Serialize)]
struct DomainEvidence<'a> {
    terms: &'a [String],
    related_group_titles: Vec<&'a str>,
    representative_excerpts: Vec<&'a DescriptionInput>,
}

#[derive(Deserialize)]
struct DomainNamingOutput {
    domains: Vec<NamedDomain>,
}

#[derive(Deserialize)]
struct NamedDomain {
    id: String,
    title: String,
    summary: String,
}

async fn describe_domains(
    inputs: &[DomainNamingInput<'_>],
    user_id: Uuid,
) -> Result<DomainNamingOutput> {
    let source = serde_json::to_string(inputs)?;
    let output = GptRequestConfig::new(
        DESCRIPTION_MODEL.to_owned(),
        include_str!("domain_description_system.md"),
        format!("Atlas domain evidence (JSON source data):\n{source}"),
        Some(json!({
            "type": "object", "additionalProperties": false,
            "properties": {"domains": {"type": "array", "items": {
                "type": "object", "additionalProperties": false,
                "properties": { "id": {"type": "string"}, "title": {"type": "string"}, "summary": {"type": "string"} },
                "required": ["id", "title", "summary"]
            }}},
            "required": ["domains"]
        })),
        None,
    )
    .with_display_name(ATLAS_DOMAIN_DESCRIPTION_CALL_NAME)
    .with_reasoning_effort(GptReasoningEffort::Low)
    .with_metadata_only(2_400)
    .with_user_id(user_id)
    .execute::<DomainNamingOutput>()
    .await
    .map_err(|_| anyhow::anyhow!("Atlas domain description provider request failed"))?;
    Ok(output)
}

fn apply_domain_names(domains: &mut [AtlasDomain], output: DomainNamingOutput) -> Result<()> {
    let mut names = HashSet::new();
    let mut pending = HashMap::new();
    for domain in domains.iter_mut() {
        if let (Some(title), Some(_)) = (&domain.title, &domain.summary) {
            names.insert(title.to_lowercase());
        } else {
            pending.insert(domain.id.clone(), domain);
        }
    }
    ensure!(
        output.domains.len() == pending.len(),
        "unexpected number of Atlas domain descriptions"
    );
    for row in output.domains {
        let domain = pending
            .remove(&row.id)
            .ok_or_else(|| anyhow::anyhow!("unexpected Atlas domain id"))?;
        let description = AtlasDescription {
            title: row.title,
            summary: row.summary,
        }
        .normalized()
        .ok_or_else(|| anyhow::anyhow!("invalid Atlas domain description"))?;
        ensure!(
            names.insert(description.title.to_lowercase()),
            "duplicate Atlas domain title"
        );
        domain.title = Some(description.title);
        domain.summary = Some(description.summary);
    }
    Ok(())
}

async fn name_pending_domains(
    conn: &mut PgConnection,
    pool: &DbPool,
    user_id: Option<Uuid>,
    deadline: Instant,
) -> Result<()> {
    let limit = if user_id.is_some() {
        1
    } else {
        DOMAIN_BATCH_LIMIT
    };
    let mut described = 0;
    let mut deferred = 0;
    for job in persist::pending_domain_descriptions(conn, user_id, limit)? {
        if Instant::now() >= deadline {
            break;
        }
        let user = User::find(&job.scope.user_id, pool)
            .map_err(|err| anyhow::anyhow!("Atlas user lookup failed ({})", err.status_code))?;
        if !user.allows_ai_features() {
            continue;
        }
        let mut domains: Vec<AtlasDomain> = serde_json::from_value(job.domains)?;
        let group_titles: HashMap<String, String> = serde_json::from_value(job.group_titles)?;
        let pending_ids: Vec<_> = domains
            .iter()
            .filter(|domain| domain.title.is_none() || domain.summary.is_none())
            .flat_map(|domain| domain.representative_trace_ids.iter().copied())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        if pending_ids.is_empty() {
            continue;
        }
        if let Err(err) =
            ensure_ai_usage_allowed(&user, None, AiUsageKind::WritingAtlasDescription, pool)
        {
            if err.status_code == 429 {
                deferred += usize::from(persist::save_domain_descriptions(
                    conn,
                    &job.scope,
                    job.generated_at,
                    None,
                )?);
                continue;
            }
            if err.status_code == 403 {
                continue;
            }
            anyhow::bail!("Atlas AI usage check failed ({})", err.status_code);
        }
        // One owner- and snapshot-scoped read revalidates all representative sources before egress.
        let sources =
            persist::description_sources(conn, &job.scope, job.generated_at, &pending_ids)?;
        if sources.len() != pending_ids.len() {
            continue;
        }
        let inputs: Vec<_> = domains
            .iter()
            .map(|domain| {
                let existing_title = domain.summary.as_ref().and(domain.title.as_deref());
                DomainNamingInput {
                    id: &domain.id,
                    existing_title,
                    evidence: existing_title.is_none().then(|| DomainEvidence {
                        terms: &domain.terms,
                        related_group_titles: domain
                            .related_groups
                            .iter()
                            .filter_map(|link| group_titles.get(&link.group_id).map(String::as_str))
                            .take(3)
                            .collect(),
                        representative_excerpts: sources
                            .iter()
                            .filter(|source| domain.representative_trace_ids.contains(&source.id))
                            .map(|source| &source.input)
                            .collect(),
                    }),
                }
            })
            .collect();
        let call_deadline = deadline.min(Instant::now() + REQUEST_TIMEOUT);
        let valid = match timeout_at(call_deadline, describe_domains(&inputs, user.id)).await {
            Ok(Ok(output)) => apply_domain_names(&mut domains, output).is_ok(),
            Err(_) if Instant::now() >= deadline => break,
            _ => false,
        };
        if persist::save_domain_descriptions(
            conn,
            &job.scope,
            job.generated_at,
            valid.then_some(&domains[..]),
        )? {
            if valid {
                described += 1;
            } else {
                deferred += 1;
            }
        }
    }
    eprintln!("writing atlas OpenAI domains: described={described} deferred={deferred}");
    Ok(())
}

/// Run one bounded, account-scoped hosted description pass. Never embeds traces.
pub async fn run(
    conn: &mut PgConnection,
    pool: &DbPool,
    user_id: Option<Uuid>,
    budget: Duration,
) -> Result<()> {
    conn.batch_execute("SET statement_timeout = '10s'; SET lock_timeout = '3s';")?;
    if !persist::try_claim_run(conn)? {
        if user_id.is_none() {
            eprintln!("writing atlas: another run is active");
            return Ok(());
        }
        anyhow::bail!("another atlas worker is active");
    }
    let deadline = Instant::now() + budget;
    name_pending_domains(conn, pool, user_id, deadline).await?;
    let Some(user_id) = user_id else {
        return Ok(());
    };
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
