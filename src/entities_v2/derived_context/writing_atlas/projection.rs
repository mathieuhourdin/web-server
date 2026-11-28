use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDateTime, Utc};
use diesel::{
    prelude::*,
    sql_types::{Array, Float4, Jsonb, Nullable, Text, Timestamp, Timestamptz, Uuid as SqlUuid},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::entities_v2::error::{ErrorType, PpdcError};

use super::model::{AtlasGroup, AtlasSnapshot, DIMENSIONS, MAX_CLUSTER_TRACES};

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Layout {
    #[default]
    Plane,
    Umap,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Scope {
    #[default]
    SelectedGroups,
    All,
    GroupCenters,
}

#[derive(Deserialize)]
pub struct ProjectionQuery {
    snapshot: DateTime<Utc>,
    #[serde(default)]
    layout: Layout,
    scope: Option<Scope>,
    a: Option<usize>,
    b: Option<usize>,
    c: Option<usize>,
}

#[derive(QueryableByName)]
struct SnapshotRow {
    #[diesel(sql_type = Nullable<Timestamptz>)]
    generated_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Nullable<Jsonb>)]
    snapshot: Option<serde_json::Value>,
}

#[derive(QueryableByName)]
struct TraceDate {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Timestamp)]
    finalized_at: NaiveDateTime,
}

#[derive(QueryableByName)]
struct VectorRow {
    #[diesel(embed)]
    trace: TraceDate,
    #[diesel(sql_type = Array<Float4>)]
    embedding: Vec<f32>,
}

#[derive(Serialize)]
struct Point {
    #[serde(skip_serializing_if = "Option::is_none")]
    trace_id: Option<Uuid>,
    group_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    finalized_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    x: f64,
    y: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    distance_from_plane: Option<f64>,
}

#[derive(Serialize)]
struct Bounds {
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}

#[derive(Serialize)]
pub(super) struct Projection {
    generated_at: DateTime<Utc>,
    layout: Layout,
    scope: Scope,
    bounds: Bounds,
    anchors: Vec<Point>,
    points: Vec<Point>,
}

impl Projection {
    fn new(
        generated_at: DateTime<Utc>,
        layout: Layout,
        scope: Scope,
        anchors: Vec<Point>,
        points: Vec<Point>,
    ) -> Self {
        let mut bounds = Bounds {
            min_x: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            min_y: f64::INFINITY,
            max_y: f64::NEG_INFINITY,
        };
        for p in anchors.iter().chain(&points) {
            bounds.min_x = bounds.min_x.min(p.x);
            bounds.max_x = bounds.max_x.max(p.x);
            bounds.min_y = bounds.min_y.min(p.y);
            bounds.max_y = bounds.max_y.max(p.y);
        }
        // A layout can be perfectly flat along one axis.
        if bounds.min_x == bounds.max_x {
            bounds.min_x -= 0.5;
            bounds.max_x += 0.5;
        }
        if bounds.min_y == bounds.max_y {
            bounds.min_y -= 0.5;
            bounds.max_y += 0.5;
        }
        Self {
            generated_at,
            layout,
            scope,
            bounds,
            anchors,
            points,
        }
    }
}

fn error(status: u32, message: &str) -> PpdcError {
    PpdcError::new(status, ErrorType::ApiError, message.into())
}

fn conflict(code: &str, message: &str) -> PpdcError {
    error(409, message).with_details(serde_json::json!({"code":code}))
}

pub(super) fn read(
    conn: &mut PgConnection,
    user_id: Uuid,
    q: ProjectionQuery,
) -> Result<Projection, PpdcError> {
    conn.build_transaction()
        .repeatable_read()
        .read_only()
        .run(|conn| {
            let row = diesel::sql_query(
            "SELECT a.generated_at, a.snapshot FROM writing_atlases a JOIN users u ON u.id=a.user_id
             WHERE a.user_id=$1 AND u.ai_features_enabled AND u.ai_features_enabled_by_admin
               AND u.principal_type='HUMAN' AND u.is_platform_user",
        )
        .bind::<SqlUuid, _>(user_id).get_result::<SnapshotRow>(conn).optional()?
        .ok_or_else(|| error(404, "Writing atlas unavailable"))?;
            let (Some(generated_at), Some(value)) = (row.generated_at, row.snapshot) else {
                return Err(conflict("atlas_pending", "Writing atlas is pending"));
            };
            if q.snapshot != generated_at {
                return Err(error(409, "Writing atlas snapshot changed").with_details(
                    serde_json::json!({"code":"snapshot_changed","generated_at":generated_at}),
                ));
            }
            let snapshot: AtlasSnapshot = serde_json::from_value(value)?;
            let group_for: HashMap<_, _> = snapshot
                .groups
                .iter()
                .enumerate()
                .flat_map(|(i, g)| g.trace_ids.iter().map(move |id| (*id, i)))
                .collect();
            match q.layout {
                Layout::Umap => {
                    if q.a.is_some() || q.b.is_some() || q.c.is_some() {
                        return Err(error(400, "UMAP does not take group anchors"));
                    }
                    if q.scope.is_some_and(|s| s != Scope::All) {
                        return Err(error(400, "UMAP supports only the all scope"));
                    }
                    read_umap(conn, user_id, generated_at, &snapshot, &group_for)
                }
                Layout::Plane => read_plane(conn, user_id, generated_at, &snapshot, &group_for, q),
            }
        })
}

fn complete_ids(
    snapshot: &AtlasSnapshot,
    group_for: &HashMap<Uuid, usize>,
) -> Result<Vec<Uuid>, PpdcError> {
    let ids: HashSet<_> = group_for
        .keys()
        .copied()
        .chain(snapshot.ungrouped_trace_ids.iter().copied())
        .collect();
    if ids.len() != snapshot.included_trace_count || ids.len() > MAX_CLUSTER_TRACES as usize {
        return Err(conflict(
            "snapshot_refresh_pending",
            "Writing atlas must refresh before showing all traces",
        ));
    }
    Ok(ids.into_iter().collect())
}

fn read_umap(
    conn: &mut PgConnection,
    user_id: Uuid,
    generated_at: DateTime<Utc>,
    snapshot: &AtlasSnapshot,
    group_for: &HashMap<Uuid, usize>,
) -> Result<Projection, PpdcError> {
    let coords = snapshot.umap.as_ref().ok_or_else(|| {
        if snapshot.umap_attempted {
            conflict("umap_unavailable", "UMAP is unavailable for this snapshot")
        } else {
            conflict("umap_pending", "UMAP is pending for this snapshot")
        }
    })?;
    let ids = complete_ids(snapshot, group_for)?;
    let traces = diesel::sql_query(
        "SELECT id, finalized_at FROM writing_atlas_eligible_traces
         WHERE user_id=$1 AND id=ANY($2) ORDER BY finalized_at, id",
    )
    .bind::<SqlUuid, _>(user_id)
    .bind::<Array<SqlUuid>, _>(&ids)
    .load::<TraceDate>(conn)?;
    let cached: HashMap<_, _> = coords.iter().map(|p| (p.trace_id, (p.x, p.y))).collect();
    if traces.len() != ids.len() || cached.len() != ids.len() || ids.is_empty() {
        return Err(conflict(
            "umap_unavailable",
            "UMAP coordinates are unavailable for this snapshot",
        ));
    }
    let points = traces
        .iter()
        .map(|trace| {
            let (x, y) = cached
                .get(&trace.id)
                .copied()
                .filter(|(x, y)| x.is_finite() && y.is_finite())
                .ok_or_else(|| {
                    conflict(
                        "umap_unavailable",
                        "UMAP coordinates are unavailable for this snapshot",
                    )
                })?;
            Ok(trace_point(
                trace,
                group_for.get(&trace.id).copied(),
                x,
                y,
                None,
            ))
        })
        .collect::<Result<Vec<_>, PpdcError>>()?;
    Ok(Projection::new(
        generated_at,
        Layout::Umap,
        Scope::All,
        vec![],
        points,
    ))
}

fn read_plane(
    conn: &mut PgConnection,
    user_id: Uuid,
    generated_at: DateTime<Utc>,
    snapshot: &AtlasSnapshot,
    group_for: &HashMap<Uuid, usize>,
    q: ProjectionQuery,
) -> Result<Projection, PpdcError> {
    let (Some(a), Some(b), Some(c)) = (q.a, q.b, q.c) else {
        return Err(error(400, "A plane requires three group anchors"));
    };
    if a == b || a == c || b == c || [a, b, c].iter().any(|i| *i >= snapshot.groups.len()) {
        return Err(error(
            400,
            "Three distinct valid group anchors are required",
        ));
    }
    let scope = q.scope.unwrap_or_default();
    let ids: Vec<Uuid> = match scope {
        Scope::All => complete_ids(snapshot, group_for)?,
        Scope::GroupCenters => group_for.keys().copied().collect(),
        Scope::SelectedGroups => [a, b, c]
            .into_iter()
            .flat_map(|i| snapshot.groups[i].trace_ids.iter().copied())
            .collect(),
    };
    if ids.len() > MAX_CLUSTER_TRACES as usize {
        return Err(conflict(
            "snapshot_refresh_pending",
            "Writing atlas must refresh before projecting these groups",
        ));
    }
    let rows = diesel::sql_query(
        "SELECT t.id, t.finalized_at, e.embedding FROM writing_atlas_eligible_traces t
         JOIN trace_embeddings e ON e.trace_id=t.id AND e.user_id=t.user_id
         WHERE t.user_id=$1 AND e.model_revision=$2 AND t.id=ANY($3)
         ORDER BY t.finalized_at, t.id",
    )
    .bind::<SqlUuid, _>(user_id)
    .bind::<Text, _>(&snapshot.model_revision)
    .bind::<Array<SqlUuid>, _>(&ids)
    .load::<VectorRow>(conn)?;
    if rows.len() != ids.len()
        || rows
            .iter()
            .any(|r| r.embedding.len() != DIMENSIONS || r.embedding.iter().any(|x| !x.is_finite()))
    {
        return Err(conflict(
            "snapshot_refresh_pending",
            "Writing atlas embeddings need to refresh",
        ));
    }
    let vectors: HashMap<_, _> = rows
        .iter()
        .map(|r| (r.trace.id, r.embedding.as_slice()))
        .collect();
    let center = |i: usize| -> Result<Vec<f64>, PpdcError> {
        let mut mean = vec![0.0; DIMENSIONS];
        let group = &snapshot.groups[i];
        if group.trace_ids.is_empty() {
            return Err(error(400, "Empty groups cannot be anchors"));
        }
        for id in &group.trace_ids {
            let v = vectors.get(id).ok_or_else(|| {
                conflict(
                    "snapshot_refresh_pending",
                    "Writing atlas embeddings need to refresh",
                )
            })?;
            for (sum, x) in mean.iter_mut().zip(*v) {
                *sum += f64::from(*x);
            }
        }
        for sum in &mut mean {
            *sum /= group.trace_ids.len() as f64;
        }
        Ok(mean)
    };
    let plane = Plane::new([center(a)?, center(b)?, center(c)?])?;
    let anchors = [a, b, c]
        .into_iter()
        .zip(plane.anchors())
        .map(|(i, (x, y))| group_point(&snapshot.groups[i], i, x, y, 0.0))
        .collect();
    let points = if scope == Scope::GroupCenters {
        (0..snapshot.groups.len())
            .filter(|i| ![a, b, c].contains(i))
            .map(|i| {
                let (x, y, d) = plane.project(&center(i)?);
                Ok(group_point(&snapshot.groups[i], i, x, y, d))
            })
            .collect::<Result<_, PpdcError>>()?
    } else {
        rows.iter()
            .map(|row| {
                let v: Vec<_> = row.embedding.iter().copied().map(f64::from).collect();
                let (x, y, d) = plane.project(&v);
                trace_point(
                    &row.trace,
                    group_for.get(&row.trace.id).copied(),
                    x,
                    y,
                    Some(d),
                )
            })
            .collect()
    };
    Ok(Projection::new(
        generated_at,
        Layout::Plane,
        scope,
        anchors,
        points,
    ))
}

fn trace_point(
    trace: &TraceDate,
    group_index: Option<usize>,
    x: f64,
    y: f64,
    distance: Option<f64>,
) -> Point {
    Point {
        trace_id: Some(trace.id),
        group_index,
        finalized_at: Some(trace.finalized_at.and_utc()),
        name: None,
        x,
        y,
        distance_from_plane: distance,
    }
}

fn group_point(group: &AtlasGroup, index: usize, x: f64, y: f64, distance: f64) -> Point {
    let name = group.title.clone().unwrap_or_else(|| {
        if group.terms.is_empty() {
            format!("Group {}", index + 1)
        } else {
            group.terms.join(" · ")
        }
    });
    Point {
        trace_id: None,
        group_index: Some(index),
        finalized_at: None,
        name: Some(name),
        x,
        y,
        distance_from_plane: Some(distance),
    }
}

struct Plane {
    centers: [Vec<f64>; 3],
    bx: f64,
    cx: f64,
    cy: f64,
    aa: f64,
    ab: f64,
    ac: f64,
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl Plane {
    fn new(centers: [Vec<f64>; 3]) -> Result<Self, PpdcError> {
        let aa = dot(&centers[0], &centers[0]);
        let ab = dot(&centers[0], &centers[1]);
        let ac = dot(&centers[0], &centers[2]);
        let bx = (dot(&centers[1], &centers[1]) - 2.0 * ab + aa)
            .max(0.0)
            .sqrt();
        let c2 = (dot(&centers[2], &centers[2]) - 2.0 * ac + aa).max(0.0);
        let collinear = || error(400, "Anchor group centers are nearly collinear");
        if bx < 1e-7 || c2 < 1e-14 {
            return Err(collinear());
        }
        let cx = (dot(&centers[1], &centers[2]) - ab - ac + aa) / bx;
        let cy = (c2 - cx * cx).max(0.0).sqrt();
        if cy / c2.sqrt() < 0.01 {
            return Err(collinear());
        }
        Ok(Self {
            centers,
            bx,
            cx,
            cy,
            aa,
            ab,
            ac,
        })
    }

    fn anchors(&self) -> [(f64, f64); 3] {
        [(0.0, 0.0), (self.bx, 0.0), (self.cx, self.cy)]
    }

    fn project(&self, v: &[f64]) -> (f64, f64, f64) {
        let da = dot(v, &self.centers[0]);
        let x = (dot(v, &self.centers[1]) - da - self.ab + self.aa) / self.bx;
        let y = (dot(v, &self.centers[2]) - da - self.ac + self.aa - self.cx * x) / self.cy;
        let d = (dot(v, v) - 2.0 * da + self.aa - x * x - y * y)
            .max(0.0)
            .sqrt();
        (x, y, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_relative_to_anchors_with_perpendicular_distance() {
        let plane = Plane::new([vec![1., 2., 3.], vec![3., 2., 3.], vec![2., 5., 3.]]).unwrap();
        assert_eq!(plane.anchors(), [(0., 0.), (2., 0.), (1., 3.)]);
        assert_eq!(plane.project(&[2., 4., 7.]), (1., 2., 4.));
        assert!(Plane::new([vec![1., 2.], vec![2., 2.], vec![4., 2.]]).is_err());
    }
}
