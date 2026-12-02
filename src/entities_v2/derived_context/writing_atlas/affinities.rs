use std::collections::{HashMap, HashSet};

use axum::{
    extract::{Extension, Path, Query},
    http::header,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Utc};
use diesel::{
    prelude::*,
    sql_types::{Array, Float4, Text, Uuid as SqlUuid},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    db::DbPool,
    entities_v2::{
        error::{ErrorType, PpdcError},
        session::Session,
    },
};

use super::{
    model::{AtlasSnapshot, DIMENSIONS, MAX_CLUSTER_TRACES, MODEL_REVISION},
    persist::snapshot_conflict,
    related::{read_source, DraftEmbedding},
};

const DEFAULT_LIMIT: usize = 5;
const MAX_LIMIT: usize = 10;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Group,
    Domain,
}

impl Kind {
    fn snapshot_key(self) -> &'static str {
        match self {
            Self::Group => "groups",
            Self::Domain => "domains",
        }
    }

    fn candidates(self, snapshot: &AtlasSnapshot) -> Vec<Candidate<'_>> {
        match self {
            Self::Group => snapshot
                .groups
                .iter()
                .filter_map(|g| {
                    Some(Candidate {
                        id: g.id.as_deref()?,
                        members: &g.trace_ids,
                    })
                })
                .collect(),
            Self::Domain => snapshot
                .domains
                .iter()
                .map(|d| Candidate {
                    id: &d.id,
                    members: &d.trace_ids,
                })
                .collect(),
        }
    }
}

struct Candidate<'a> {
    id: &'a str,
    members: &'a [Uuid],
}

type Centers = HashMap<String, Vec<f32>>;

/// Stored beside the public snapshot fields, never part of its API DTO.
#[derive(Serialize)]
pub(super) struct Centroids {
    groups: Centers,
    domains: Centers,
}

impl Centroids {
    pub(super) fn build<'a>(
        snapshot: &AtlasSnapshot,
        vectors: impl IntoIterator<Item = (Uuid, &'a [f32])>,
    ) -> Self {
        let vectors: HashMap<_, _> = vectors.into_iter().collect();
        let centers = |kind: Kind| {
            kind.candidates(snapshot)
                .into_iter()
                .filter_map(|candidate| {
                    let center = mean(candidate.members, |id| vectors.get(id).copied())?;
                    Some((candidate.id.to_owned(), center))
                })
                .collect()
        };
        Self {
            groups: centers(Kind::Group),
            domains: centers(Kind::Domain),
        }
    }
}

fn mean<'a>(members: &[Uuid], lookup: impl Fn(&Uuid) -> Option<&'a [f32]>) -> Option<Vec<f32>> {
    if members.is_empty() {
        return None;
    }
    let mut sum = vec![0.0f64; DIMENSIONS];
    for id in members {
        let vector = lookup(id).filter(|v| v.len() == DIMENSIONS)?;
        for (sum, &coordinate) in sum.iter_mut().zip(vector) {
            *sum += f64::from(coordinate);
        }
    }
    let count = members.len() as f64;
    let center: Vec<_> = sum.into_iter().map(|sum| (sum / count) as f32).collect();
    norm(&center).map(|_| center)
}

fn norm(vector: &[f32]) -> Option<f64> {
    if vector.len() != DIMENSIONS {
        return None;
    }
    let square: f64 = vector.iter().map(|&x| f64::from(x).powi(2)).sum();
    (square.is_finite() && square > 0.0).then(|| square.sqrt())
}

#[derive(Deserialize)]
pub struct AffinitiesQuery {
    kind: Kind,
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
struct Affinity {
    id: String,
    similarity: f64,
    is_member: bool,
}

#[derive(Serialize)]
pub(super) struct AffinitiesResponse {
    kind: Kind,
    generated_at: Option<DateTime<Utc>>,
    items: Vec<Affinity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    draft_embedding: Option<DraftEmbedding>,
}

pub async fn get(
    Extension(pool): Extension<DbPool>,
    Extension(session): Extension<Session>,
    Path(trace_id): Path<Uuid>,
    Query(query): Query<AffinitiesQuery>,
) -> Result<impl IntoResponse, PpdcError> {
    let user_id = session.user_id.ok_or_else(PpdcError::unauthorized)?;
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(PpdcError::new(
            400,
            ErrorType::ApiError,
            format!("limit must be between 1 and {MAX_LIMIT}"),
        ));
    }
    let result = tokio::task::spawn_blocking(move || {
        let mut conn = pool.get()?;
        read(&mut conn, user_id, trace_id, query.kind, limit)
    })
    .await
    .map_err(|_| {
        PpdcError::new(
            500,
            ErrorType::InternalError,
            "Atlas affinity lookup failed".into(),
        )
    })??;
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(result)))
}

fn incomplete_snapshot() -> PpdcError {
    snapshot_conflict(
        "snapshot_refresh_pending",
        "Writing atlas embeddings need to refresh",
    )
}

pub(super) fn read(
    conn: &mut PgConnection,
    user_id: Uuid,
    trace_id: Uuid,
    kind: Kind,
    limit: usize,
) -> Result<AffinitiesResponse, PpdcError> {
    conn.build_transaction()
        .repeatable_read()
        .read_only()
        .run(|conn| {
            let source = read_source(conn, user_id, trace_id, Some(kind.snapshot_key()))?;
            let mut result = AffinitiesResponse {
                kind,
                generated_at: source.generated_at,
                items: Vec::new(),
                draft_embedding: source.draft(),
            };
            let (Some(value), Some(vector)) = (source.snapshot, source.query_vector) else {
                return Ok(result);
            };
            let Some(source_norm) = norm(&vector) else {
                return Ok(result);
            };
            let snapshot: AtlasSnapshot = serde_json::from_value(value)?;
            if snapshot.model_revision != MODEL_REVISION {
                return Err(incomplete_snapshot());
            }
            let candidates = kind.candidates(&snapshot);
            let mut centers: Centers = source
                .centroids
                .and_then(|value| serde_json::from_value(value).ok())
                .unwrap_or_default();
            centers.retain(|_, center| norm(center).is_some());

            // Old snapshots have no centroids. Fetch all missing members once,
            // scoped to the author and current eligibility, without writing on GET.
            let missing: HashSet<_> = candidates
                .iter()
                .filter(|candidate| !centers.contains_key(candidate.id))
                .flat_map(|candidate| candidate.members.iter().copied())
                .collect();
            if !missing.is_empty() {
                let vectors = read_members(conn, user_id, missing)?;
                for candidate in &candidates {
                    if !centers.contains_key(candidate.id) {
                        let center =
                            mean(candidate.members, |id| vectors.get(id).map(Vec::as_slice))
                                .ok_or_else(incomplete_snapshot)?;
                        centers.insert(candidate.id.to_owned(), center);
                    }
                }
            }
            result.items = rank(&candidates, &centers, &vector, source_norm, trace_id, limit);
            Ok(result)
        })
}

fn read_members(
    conn: &mut PgConnection,
    user_id: Uuid,
    ids: HashSet<Uuid>,
) -> Result<HashMap<Uuid, Vec<f32>>, PpdcError> {
    if ids.len() > MAX_CLUSTER_TRACES as usize {
        return Err(incomplete_snapshot());
    }
    #[derive(QueryableByName)]
    struct Member {
        #[diesel(sql_type = SqlUuid)]
        trace_id: Uuid,
        #[diesel(sql_type = Array<Float4>)]
        embedding: Vec<f32>,
    }
    Ok(diesel::sql_query(
        "SELECT e.trace_id, e.embedding FROM trace_embeddings e
         JOIN writing_atlas_eligible_traces t ON t.id = e.trace_id AND t.user_id = e.user_id
         WHERE e.user_id = $1 AND e.model_revision = $2 AND e.trace_id = ANY($3)",
    )
    .bind::<SqlUuid, _>(user_id)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Array<SqlUuid>, _>(ids.into_iter().collect::<Vec<_>>())
    .load::<Member>(conn)?
    .into_iter()
    .map(|row| (row.trace_id, row.embedding))
    .collect())
}

fn rank(
    candidates: &[Candidate<'_>],
    centers: &Centers,
    vector: &[f32],
    source_norm: f64,
    trace_id: Uuid,
    limit: usize,
) -> Vec<Affinity> {
    let mut items: Vec<_> = candidates
        .iter()
        .filter_map(|candidate| {
            let center = centers.get(candidate.id)?;
            let dot: f64 = vector
                .iter()
                .zip(center)
                .map(|(&x, &y)| f64::from(x) * f64::from(y))
                .sum();
            Some(Affinity {
                id: candidate.id.to_owned(),
                similarity: (dot / (source_norm * norm(center)?)).clamp(-1.0, 1.0),
                is_member: candidate.members.contains(&trace_id),
            })
        })
        .collect();
    items.sort_unstable_by(|a, b| {
        b.similarity
            .total_cmp(&a.similarity)
            .then_with(|| a.id.cmp(&b.id))
    });
    items.truncate(limit);
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mean_and_rank_in_the_original_embedding_space() {
        let [a, b, c] = [1, 2, 3].map(Uuid::from_u128);
        let vec = |x, y| {
            let mut v = vec![0.0; DIMENSIONS];
            (v[0], v[1]) = (x, y);
            v
        };
        let vectors = HashMap::from([(a, vec(1.0, 0.0)), (b, vec(0.0, 1.0))]);
        let lookup = |id: &Uuid| vectors.get(id).map(Vec::as_slice);
        let both = mean(&[a, b], lookup).unwrap();
        assert_eq!(&both[..2], &[0.5, 0.5]);
        assert!(mean(&[a, c], lookup).is_none());
        let candidates = [
            Candidate {
                id: "g_01",
                members: &[b],
            },
            Candidate {
                id: "g_02",
                members: &[a, b],
            },
        ];
        let centers = Centers::from([("g_01".into(), vectors[&b].clone()), ("g_02".into(), both)]);
        let items = rank(&candidates, &centers, &vectors[&a], 1.0, a, 1);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "g_02");
        assert!(items[0].is_member);
        assert!((items[0].similarity - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-10);
    }
}
