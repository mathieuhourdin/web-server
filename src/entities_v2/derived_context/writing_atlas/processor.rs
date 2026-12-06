use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    process::Stdio,
    time::Duration,
};

use anyhow::{bail, ensure, Context, Result};
use diesel::{connection::SimpleConnection, PgConnection};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdout, Command},
    time::{timeout, timeout_at, Instant},
};

use super::{
    affinities::Centroids,
    episodes,
    model::{
        AtlasDescription, AtlasDomain, AtlasGroup, AtlasSnapshot, DomainGroupLink, UmapPoint,
        DIMENSIONS, MODEL_REVISION,
    },
    passages, persist,
};

pub(super) const EMBEDDING_BATCH: i64 = 8;

#[derive(Default, Deserialize)]
struct Clustering {
    groups: Vec<AtlasGroup>,
    domains: Vec<AtlasDomain>,
    group_display_order: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// One-shot: embeds missing finalized traces, then groups. Kept for local
    /// tools and rollback; refuses to run while the persistent worker is up.
    Legacy,
    /// One-shot: grouping and UMAP only. Never sends `embed`.
    GroupOnly,
    /// One-shot: hosted-free local group descriptions.
    Enrich,
}

pub struct Options {
    pub budget: Duration,
    pub python: PathBuf,
    pub script: PathBuf,
    pub model_dir: PathBuf,
    pub mode: Mode,
}

pub(super) struct ComputeWorker {
    process: Child,
    output: BufReader<ChildStdout>,
}

impl ComputeWorker {
    pub(super) fn start(opts: &Options) -> Result<Self> {
        let mut process = Command::new(&opts.python)
            .arg(&opts.script)
            .arg(&opts.model_dir)
            .env_clear() // In particular, do not give Python the database credentials.
            .env("HF_HUB_OFFLINE", "1")
            .env("HF_HUB_DISABLE_TELEMETRY", "1")
            .env("HOME", "/tmp")
            .env("PYTHONUTF8", "1")
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("TOKENIZERS_PARALLELISM", "false")
            .env("OMP_NUM_THREADS", "1")
            .env("OPENBLAS_NUM_THREADS", "1")
            .env("MKL_NUM_THREADS", "1")
            .env("NUMBA_NUM_THREADS", "1")
            .env("VECLIB_MAXIMUM_THREADS", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .context("start the local writing atlas compute worker")?;
        let output = BufReader::new(process.stdout.take().context("worker stdout unavailable")?);
        Ok(Self { process, output })
    }

    pub(super) async fn call<Req: Serialize, Res: DeserializeOwned>(
        &mut self,
        op: &str,
        rows: &[Req],
    ) -> Result<Res> {
        self.call_with::<Req, (), Res>(op, rows, None).await
    }

    pub(super) async fn call_with<Req: Serialize, P: Serialize, Res: DeserializeOwned>(
        &mut self,
        op: &str,
        rows: &[Req],
        params: Option<&P>,
    ) -> Result<Res> {
        #[derive(Serialize)]
        struct Request<'a, T, P> {
            op: &'a str,
            rows: &'a [T],
            #[serde(skip_serializing_if = "Option::is_none")]
            params: Option<&'a P>,
        }
        let mut payload = serde_json::to_vec(&Request { op, rows, params })?;
        payload.push(b'\n');
        self.process
            .stdin
            .as_mut()
            .context("worker stdin unavailable")?
            .write_all(&payload)
            .await
            .context("send request to writing atlas worker")?;
        let mut response = String::new();
        if self.output.read_line(&mut response).await? == 0 {
            bail!("writing atlas worker exited before responding");
        }
        serde_json::from_str(&response)
            .map_err(|_| anyhow::anyhow!("invalid writing atlas worker response"))
    }

    /// Peak resident memory of the child (Linux only), for capacity logs.
    pub(super) fn peak_rss_kb(&self) -> Option<u64> {
        let status =
            std::fs::read_to_string(format!("/proc/{}/status", self.process.id()?)).ok()?;
        status
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))
            .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
    }

    pub(super) async fn finish(mut self) {
        // Release model resources on EOF, still kill on drop if it hangs.
        drop(self.process.stdin.take());
        let _ = timeout(Duration::from_secs(2), self.process.wait()).await;
    }
}

pub(super) fn worker<'a>(
    worker: &'a mut Option<ComputeWorker>,
    opts: &Options,
) -> Result<&'a mut ComputeWorker> {
    if worker.is_none() {
        *worker = Some(ComputeWorker::start(opts)?);
    }
    Ok(worker.as_mut().unwrap())
}

pub async fn run(conn: &mut PgConnection, opts: &Options) -> Result<()> {
    conn.batch_execute("SET statement_timeout = '10s'; SET lock_timeout = '3s';")?;
    if !persist::try_claim_run(conn)? {
        eprintln!("writing atlas: another run is active");
        return Ok(());
    }
    let deadline = Instant::now() + opts.budget;
    if opts.mode == Mode::Enrich {
        return enrich(conn, opts, deadline).await;
    }
    // Only one process on the VM may load BGE-M3.
    if opts.mode == Mode::Legacy && !persist::try_claim_embedding_owner(conn)? {
        eprintln!("writing atlas: the persistent embedding worker is active; use --group-only");
        return Ok(());
    }
    let group_only = opts.mode == Mode::GroupOnly;
    let mut compute = None;
    let mut embedded = 0;
    let mut published = 0;
    let mut grouped_users = HashSet::new();

    while Instant::now() < deadline {
        let Some(job) = persist::next_job(conn, group_only)? else {
            break;
        };
        if group_only && !grouped_users.insert(job.user_id) {
            // Each user once per run; never spin on one still awaiting vectors.
            break;
        }
        let traces = if group_only {
            Vec::new()
        } else {
            passages::within_budget(persist::missing(conn, &job, EMBEDDING_BATCH)?)
        };
        if !traces.is_empty() {
            let rows: Vec<_> = traces.iter().map(passages::PassageRow::from).collect();
            let Ok(result) = timeout_at(
                deadline,
                worker(&mut compute, opts)?.call("embed_passages", &rows),
            )
            .await
            else {
                break;
            };
            let embeddings: Vec<passages::EmbeddedTrace> = result?;
            let lengths: Vec<_> = traces
                .iter()
                .map(persist::TraceInput::source_chars)
                .collect();
            passages::ensure_embedded(&embeddings, &lengths)?;
            embedded += persist::save_embeddings(conn, &job, &traces, embeddings)?;
            // Re-select the next user so a large backfill doesn't monopolize a run.
            continue;
        }

        let mut inputs = persist::cluster_inputs(conn, &job)?;
        let Clustering {
            mut groups,
            mut domains,
            group_display_order,
        } = if inputs.len() < 5 {
            Clustering::default()
        } else {
            let Ok(result) = timeout_at(
                deadline,
                worker(&mut compute, opts)?.call("cluster", &inputs),
            )
            .await
            else {
                break;
            };
            result?
        };
        let grouped = validate_groups(&groups, &inputs)?;
        for (index, group) in groups.iter_mut().enumerate() {
            group.id = Some(format!("g_{:02}", index + 1));
        }
        let group_display_order = display_group_ids(&groups, &group_display_order)?;
        link_domains(&mut domains, &groups, inputs.iter().map(|row| row.id))?;
        let snapshot = AtlasSnapshot {
            model_revision: MODEL_REVISION.into(),
            total_trace_count: inputs.first().map_or(0, |entry| entry.total),
            included_trace_count: inputs.len(),
            ungrouped_trace_count: inputs.len() - grouped,
            ungrouped_trace_ids: {
                let grouped_ids: HashSet<_> = groups
                    .iter()
                    .flat_map(|g| g.trace_ids.iter().copied())
                    .collect();
                inputs
                    .iter()
                    .filter(|row| !grouped_ids.contains(&row.id))
                    .map(|row| row.id)
                    .collect()
            },
            umap: None,
            umap_attempted: false,
            groups,
            group_display_order,
            domains,
        };
        let centroids = Centroids::build(
            &snapshot,
            inputs.iter().map(|row| (row.id, row.embedding.as_slice())),
        );
        if let Some(generated_at) = persist::publish_snapshot(conn, &job, snapshot, &centroids)? {
            published += 1;
            // Publish grouping first; an optional layout timeout never rolls it back.
            // If the remaining budget is too small, leave it pending for a fresh run.
            if inputs.len() >= 3
                && deadline.saturating_duration_since(Instant::now()) < Duration::from_secs(20)
            {
                break;
            }
            // UMAP only needs embeddings; don't send the lexical input twice.
            for input in &mut inputs {
                input.body_excerpt = None;
            }
            let points: Option<Vec<UmapPoint>> = if inputs.len() >= 3 {
                match worker(&mut compute, opts) {
                    Ok(worker) => match timeout_at(deadline, worker.call("umap", &inputs)).await {
                        Ok(Ok(points)) => points,
                        _ => {
                            compute.take();
                            None
                        }
                    },
                    Err(_) => None,
                }
            } else {
                None
            };
            let points = points.filter(|points| {
                let mut expected: HashSet<_> = inputs.iter().map(|row| row.id).collect();
                points.len() == inputs.len()
                    && points
                        .iter()
                        .all(|p| p.x.is_finite() && p.y.is_finite() && expected.remove(&p.trace_id))
            });
            persist::save_umap_attempt(conn, &job, generated_at, points.as_deref())?;
        }
    }
    // Episodes after the Atlas: they only need saved passages, never the embedding model.
    let episode_users = if Instant::now() < deadline {
        episodes::run_pending(conn, opts, &mut compute, deadline).await?
    } else {
        0
    };
    let budget_exhausted = Instant::now() >= deadline;
    if let Some(compute) = compute {
        if !budget_exhausted {
            compute.finish().await;
        }
    }
    eprintln!(
        "writing atlas: embedded={embedded} published={published} episode_users={episode_users} budget_exhausted={budget_exhausted}"
    );
    Ok(())
}

async fn enrich(conn: &mut PgConnection, opts: &Options, deadline: Instant) -> Result<()> {
    let mut compute = None;
    let mut described = 0;
    let mut deferred = 0;
    for job in persist::pending_descriptions(conn, None, 24)? {
        if Instant::now() >= deadline {
            break;
        }
        let inputs = persist::description_inputs(conn, &job)?;
        if inputs.is_empty() || inputs.len() != job.representative_trace_ids.len() {
            continue;
        }
        let Ok(result) = timeout_at(
            deadline,
            worker(&mut compute, opts)?.call("describe", &inputs),
        )
        .await
        else {
            break;
        };
        let description: Option<AtlasDescription> = result?;
        let valid = description.and_then(AtlasDescription::normalized);
        if persist::save_description(conn, &job, valid.as_ref())? {
            if valid.is_some() {
                described += 1;
            } else {
                deferred += 1;
            }
        }
    }
    let budget_exhausted = Instant::now() >= deadline;
    if let Some(compute) = compute {
        if !budget_exhausted {
            compute.finish().await;
        }
    }
    eprintln!("writing atlas enrichment: described={described} deferred={deferred} budget_exhausted={budget_exhausted}");
    Ok(())
}

pub(super) fn ensure_embeddings(embeddings: &[Vec<f32>], expected: usize) -> Result<()> {
    ensure!(
        embeddings.len() == expected
            && embeddings
                .iter()
                .all(|v| v.len() == DIMENSIONS && v.iter().all(|number| number.is_finite())),
        "unexpected writing atlas embedding shape"
    );
    Ok(())
}

fn validate_groups(groups: &[AtlasGroup], inputs: &[persist::ClusterInput]) -> Result<usize> {
    let eligible: HashSet<_> = inputs.iter().map(|row| row.id).collect();
    let mut grouped = HashSet::new();
    for group in groups {
        ensure!(
            group.trace_ids.len() >= 5
                && group
                    .trace_ids
                    .iter()
                    .all(|id| { eligible.contains(id) && grouped.insert(*id) }),
            "invalid writing atlas group membership"
        );
        let rank = group
            .ranked_traces
            .as_ref()
            .context("writing atlas worker did not return ranks")?;
        let mut members: HashSet<_> = group.trace_ids.iter().collect();
        ensure!(
            rank.len() == group.trace_ids.len()
                && rank.iter().all(|row| {
                    (-1.0..=1.0).contains(&row.centrality) && members.remove(&row.trace_id)
                })
                && rank
                    .windows(2)
                    .all(|pair| pair[0].centrality >= pair[1].centrality),
            "invalid writing atlas ranking"
        );
        ensure!(
            group
                .representative_trace_ids
                .iter()
                .copied()
                .eq(rank.iter().take(4).map(|row| row.trace_id)),
            "invalid writing atlas representatives"
        );
        ensure!(
            group.terms.len() <= 6 && group.terms.iter().all(|term| term.chars().count() <= 64),
            "invalid writing atlas keywords"
        );
        ensure!(
            group.fallback_title.as_ref().is_none_or(|label| {
                (1..=100).contains(&label.trim().chars().count())
                    && label.chars().all(|c| !c.is_control())
            }),
            "invalid writing atlas fallback label"
        );
    }
    Ok(grouped.len())
}

fn display_group_ids(groups: &[AtlasGroup], order: &[usize]) -> Result<Vec<String>> {
    ensure!(
        order.len() == groups.len(),
        "incomplete Atlas group display order"
    );
    let mut seen = HashSet::with_capacity(order.len());
    order
        .iter()
        .map(|&index| {
            ensure!(seen.insert(index), "repeated group in Atlas display order");
            groups
                .get(index)
                .and_then(|group| group.id.clone())
                .context("unknown group in Atlas display order")
        })
        .collect()
}

fn link_domains(
    domains: &mut [AtlasDomain],
    groups: &[AtlasGroup],
    eligible: impl IntoIterator<Item = uuid::Uuid>,
) -> Result<()> {
    ensure!(domains.len() <= 6, "too many writing atlas domains");
    let eligible: HashSet<_> = eligible.into_iter().collect();
    let mut memberships = HashMap::<_, usize>::new();
    for (index, domain) in domains.iter_mut().enumerate() {
        let members: HashSet<_> = domain.trace_ids.iter().copied().collect();
        let representatives: HashSet<_> = domain.representative_trace_ids.iter().copied().collect();
        ensure!(
            domain.id == format!("d_{:02}", index + 1)
                && members.len() >= 8
                && members.len() == domain.trace_ids.len()
                && (1..=4).contains(&representatives.len())
                && representatives.len() == domain.representative_trace_ids.len()
                && representatives.is_subset(&members)
                && domain.terms.len() <= 6
                && domain.terms.iter().all(|term| term.chars().count() <= 64)
                && members.iter().all(|id| {
                    let count = memberships.entry(*id).or_default();
                    *count += 1;
                    *count <= 2 && eligible.contains(id)
                }),
            "invalid writing atlas domain membership"
        );
        domain.related_groups = groups
            .iter()
            .filter_map(|group| {
                let count = group
                    .trace_ids
                    .iter()
                    .filter(|id| members.contains(id))
                    .count();
                (count >= 2 && count * 3 >= group.trace_ids.len()).then(|| DomainGroupLink {
                    group_id: group.id.clone().expect("group IDs assigned before linking"),
                    shared_trace_count: count,
                })
            })
            .collect();
        domain.related_groups.sort_by(|a, b| {
            b.shared_trace_count
                .cmp(&a.shared_trace_count)
                .then_with(|| a.group_id.cmp(&b.group_id))
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn display_order_maps_a_complete_permutation_of_group_indices_to_ids() {
        let groups = ["g_01", "g_02"].map(|id| {
            serde_json::from_value::<AtlasGroup>(json!({
                "id": id, "trace_ids": [], "terms": [], "representative_trace_ids": [],
            }))
            .unwrap()
        });
        assert_eq!(
            display_group_ids(&groups, &[1, 0]).unwrap(),
            ["g_02", "g_01"]
        );
        assert!(display_group_ids(&groups, &[0]).is_err());
        assert!(display_group_ids(&groups, &[0, 0]).is_err());
        assert!(display_group_ids(&groups, &[0, 2]).is_err());
    }

    #[test]
    fn domain_links_allow_two_domains_per_group_and_keep_ungrouped_traces() {
        let eligible: Vec<_> = (1..=16).map(Uuid::from_u128).collect();
        let groups = serde_json::from_value::<Vec<AtlasGroup>>(json!([
            {"id": "g_01", "trace_ids": &eligible[..6], "terms": [], "representative_trace_ids": []},
            {"id": "g_02", "trace_ids": &eligible[6..12], "terms": [], "representative_trace_ids": []}
        ])).unwrap();
        let overlapping = [&eligible[3..7], &eligible[12..]].concat();
        let mut domains = serde_json::from_value::<Vec<AtlasDomain>>(json!([
            {"id": "d_01", "trace_ids": &eligible[..8], "terms": [], "representative_trace_ids": &eligible[..1]},
            {"id": "d_02", "trace_ids": overlapping, "terms": [], "representative_trace_ids": &eligible[12..13]}
        ])).unwrap();
        link_domains(&mut domains, &groups, eligible.iter().copied()).unwrap();
        assert_eq!(
            serde_json::to_value(&domains[0].related_groups).unwrap(),
            json!([
                {"group_id": "g_01", "shared_trace_count": 6},
                {"group_id": "g_02", "shared_trace_count": 2}
            ])
        );
        assert_eq!(
            serde_json::to_value(&domains[1].related_groups).unwrap(),
            json!([
                {"group_id": "g_01", "shared_trace_count": 3}
            ])
        );
        assert!(domains[1].trace_ids.contains(&eligible[15]));
    }
}
