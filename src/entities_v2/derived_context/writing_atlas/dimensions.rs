//! Writing dimensions: embed their sentence pairs and compute their axes.
//!
//! A dimension is a unit direction in the embedding space, built from minimal
//! pairs: `axis = normalize(mean(clear − neutral))` over its `build` pairs,
//! optionally with the direction of another dimension removed
//! (`orthogonal_to`, e.g. the general emotional load). Its `validation` pairs
//! set the scale: their mean neutral score is the 0, their mean clear score
//! the 1. Trace scores are dot products computed on read (`dimension_scores`).

use std::collections::HashSet;

use diesel::prelude::*;
use diesel::sql_types::{Array, BigInt, Double, Float4, Integer, Nullable, Text, Uuid as SqlUuid};
use uuid::Uuid;

use super::model::{DIMENSIONS, MODEL_REVISION};

/// Pairs per embedding call (two sentences each, within the worker's limit of 8).
pub(super) const PAIR_BATCH: i64 = 4;

#[derive(QueryableByName, Debug)]
pub(super) struct PendingPair {
    #[diesel(sql_type = SqlUuid)]
    pub id: Uuid,
    #[diesel(sql_type = Text)]
    pub clear_text: String,
    #[diesel(sql_type = Text)]
    pub neutral_text: String,
}

/// Pairs of non-retired dimensions without vectors for the current model.
pub(super) fn pending_pairs(conn: &mut PgConnection, limit: i64) -> QueryResult<Vec<PendingPair>> {
    diesel::sql_query(
        "SELECT p.id, p.clear_text, p.neutral_text
         FROM atlas_dimension_pairs p JOIN atlas_dimensions d ON d.id = p.dimension_id
         WHERE d.status <> 'retired' AND p.model_revision IS DISTINCT FROM $1
         ORDER BY d.position, p.dimension_id, p.purpose, p.position
         LIMIT $2",
    )
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<BigInt, _>(limit)
    .load(conn)
}

/// Saves a pair's vectors only if its sentences did not change meanwhile.
pub(super) fn save_pair(
    conn: &mut PgConnection,
    pair: &PendingPair,
    clear: Vec<f32>,
    neutral: Vec<f32>,
) -> QueryResult<bool> {
    diesel::sql_query(
        "UPDATE atlas_dimension_pairs
         SET clear_embedding = $4, neutral_embedding = $5, model_revision = $6
         WHERE id = $1 AND clear_text = $2 AND neutral_text = $3",
    )
    .bind::<SqlUuid, _>(pair.id)
    .bind::<Text, _>(&pair.clear_text)
    .bind::<Text, _>(&pair.neutral_text)
    .bind::<Array<Float4>, _>(clear)
    .bind::<Array<Float4>, _>(neutral)
    .bind::<Text, _>(MODEL_REVISION)
    .execute(conn)
    .map(|n| n > 0)
}

#[derive(QueryableByName, Debug)]
pub(super) struct StaleDimension {
    #[diesel(sql_type = Text)]
    pub id: String,
    #[diesel(sql_type = Nullable<Text>)]
    pub orthogonal_to: Option<String>,
    #[diesel(sql_type = Text)]
    pub pairs_hash: String,
}

/// Dimensions whose pairs (and orthogonalization reference) are all embedded,
/// but whose current-model axis is missing or was built from other pairs.
pub(super) fn stale_dimensions(conn: &mut PgConnection) -> QueryResult<Vec<StaleDimension>> {
    diesel::sql_query(
        "SELECT d.id, d.orthogonal_to, atlas_dimension_pairs_hash(d.id) AS pairs_hash
         FROM atlas_dimensions d
         WHERE d.status <> 'retired'
           AND EXISTS (SELECT 1 FROM atlas_dimension_pairs p WHERE p.dimension_id = d.id AND p.purpose = 'build')
           AND EXISTS (SELECT 1 FROM atlas_dimension_pairs p WHERE p.dimension_id = d.id AND p.purpose = 'validation')
           AND (d.orthogonal_to IS NULL OR EXISTS (
               SELECT 1 FROM atlas_dimension_pairs p WHERE p.dimension_id = d.orthogonal_to AND p.purpose = 'build'))
           AND NOT EXISTS (
               SELECT 1 FROM atlas_dimension_pairs p
               WHERE (p.dimension_id = d.id OR (p.dimension_id = d.orthogonal_to AND p.purpose = 'build'))
                 AND p.model_revision IS DISTINCT FROM $1)
           AND NOT EXISTS (
               SELECT 1 FROM atlas_dimension_axes a
               WHERE a.dimension_id = d.id AND a.model_revision = $1
                 AND a.pairs_hash = atlas_dimension_pairs_hash(d.id))
         ORDER BY d.position, d.id",
    )
    .bind::<Text, _>(MODEL_REVISION)
    .load(conn)
}

#[derive(QueryableByName)]
struct PairVectors {
    #[diesel(sql_type = Text)]
    dimension_id: String,
    #[diesel(sql_type = Text)]
    purpose: String,
    #[diesel(sql_type = Array<Float4>)]
    clear_embedding: Vec<f32>,
    #[diesel(sql_type = Array<Float4>)]
    neutral_embedding: Vec<f32>,
}

pub(super) type Pair = (Vec<f64>, Vec<f64>);

#[derive(Debug, PartialEq)]
pub(super) struct Axis {
    pub axis: Vec<f64>,
    pub neutral_ref: f64,
    pub clear_ref: f64,
    pub validation_wins: i32,
    pub validation_pairs: i32,
}

fn unit(v: Vec<f64>) -> Option<Vec<f64>> {
    let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    (norm.is_finite() && norm > 1e-9).then(|| v.into_iter().map(|x| x / norm).collect())
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// `normalize(mean(clear − neutral))` over unit-normalized sentence vectors.
pub(super) fn direction(pairs: &[Pair]) -> Option<Vec<f64>> {
    let mut sum = vec![0.0; DIMENSIONS];
    for (clear, neutral) in pairs {
        for (s, (c, n)) in sum.iter_mut().zip(clear.iter().zip(neutral)) {
            *s += c - n;
        }
    }
    (!pairs.is_empty()).then_some(())?;
    unit(sum)
}

/// The axis and its reference scale. `None` for a degenerate definition
/// (identical sentences, or an axis that collapses once orthogonalized).
pub(super) fn compute_axis(
    build: &[Pair],
    validation: &[Pair],
    orthogonal_to: Option<&[Pair]>,
) -> Option<Axis> {
    let mut axis = direction(build)?;
    if let Some(reference) = orthogonal_to {
        let reference = direction(reference)?;
        let along = dot(&axis, &reference);
        axis = unit(
            axis.iter()
                .zip(&reference)
                .map(|(a, r)| a - along * r)
                .collect(),
        )?;
    }
    if validation.is_empty() {
        return None;
    }
    let (mut clear, mut neutral, mut wins) = (0.0, 0.0, 0);
    for (c, n) in validation {
        let (sc, sn) = (dot(c, &axis), dot(n, &axis));
        clear += sc;
        neutral += sn;
        wins += i32::from(sc > sn);
    }
    let count = validation.len() as f64;
    Some(Axis {
        axis,
        neutral_ref: neutral / count,
        clear_ref: clear / count,
        validation_wins: wins,
        validation_pairs: validation.len() as i32,
    })
}

pub(super) fn normalized(v: Vec<f32>) -> Option<Vec<f64>> {
    (v.len() == DIMENSIONS).then_some(())?;
    unit(v.into_iter().map(f64::from).collect())
}

/// Recomputes stale axes. Each one is read and written in one repeatable-read
/// transaction, and saved only if the pairs still hash to what was read.
/// `skipped` remembers degenerate definitions so they are not retried every
/// poll; editing the pairs changes the hash and retries them.
pub(super) fn recompute_axes(
    conn: &mut PgConnection,
    skipped: &mut HashSet<String>,
) -> QueryResult<usize> {
    let mut saved = 0;
    for stale in stale_dimensions(conn)? {
        if skipped.contains(&stale.pairs_hash) {
            continue;
        }
        let outcome = conn.build_transaction().repeatable_read().run(|conn| {
            let rows: Vec<PairVectors> = diesel::sql_query(
                "SELECT dimension_id, purpose, clear_embedding, neutral_embedding
                 FROM atlas_dimension_pairs
                 WHERE model_revision = $3
                   AND (dimension_id = $1 OR (dimension_id = $2 AND purpose = 'build'))
                 ORDER BY dimension_id, purpose, position",
            )
            .bind::<Text, _>(&stale.id)
            .bind::<Nullable<Text>, _>(&stale.orthogonal_to)
            .bind::<Text, _>(MODEL_REVISION)
            .load(conn)?;
            let (mut build, mut validation, mut reference) = (vec![], vec![], vec![]);
            for row in rows {
                let (Some(c), Some(n)) = (
                    normalized(row.clear_embedding),
                    normalized(row.neutral_embedding),
                ) else {
                    return Ok(None);
                };
                match (row.dimension_id == stale.id, row.purpose.as_str()) {
                    (true, "build") => build.push((c, n)),
                    (true, _) => validation.push((c, n)),
                    (false, _) => reference.push((c, n)),
                }
            }
            let Some(axis) = compute_axis(
                &build,
                &validation,
                stale.orthogonal_to.as_ref().map(|_| &reference[..]),
            ) else {
                return Ok(None);
            };
            let vector: Vec<f32> = axis.axis.iter().map(|&x| x as f32).collect();
            let written = diesel::sql_query(
                "INSERT INTO atlas_dimension_axes
                     (dimension_id, model_revision, pairs_hash, axis, neutral_ref, clear_ref,
                      validation_wins, validation_pairs)
                 SELECT $1, $2, $3, $4, $5, $6, $7, $8
                 WHERE atlas_dimension_pairs_hash($1) = $3
                 ON CONFLICT (dimension_id, model_revision) DO UPDATE SET
                     pairs_hash = EXCLUDED.pairs_hash, axis = EXCLUDED.axis,
                     neutral_ref = EXCLUDED.neutral_ref, clear_ref = EXCLUDED.clear_ref,
                     validation_wins = EXCLUDED.validation_wins,
                     validation_pairs = EXCLUDED.validation_pairs, computed_at = now()",
            )
            .bind::<Text, _>(&stale.id)
            .bind::<Text, _>(MODEL_REVISION)
            .bind::<Text, _>(&stale.pairs_hash)
            .bind::<Array<Float4>, _>(vector)
            .bind::<Double, _>(axis.neutral_ref)
            .bind::<Double, _>(axis.clear_ref)
            .bind::<Integer, _>(axis.validation_wins)
            .bind::<Integer, _>(axis.validation_pairs)
            .execute(conn)?;
            QueryResult::Ok(Some((written, axis)))
        })?;
        match outcome {
            Some((written, axis)) => {
                saved += written;
                eprintln!(
                    "writing atlas dimensions: axis {} validation={}/{} scale=[{:.3}, {:.3}]",
                    stale.id,
                    axis.validation_wins,
                    axis.validation_pairs,
                    axis.neutral_ref,
                    axis.clear_ref
                );
            }
            None => {
                eprintln!(
                    "writing atlas dimensions: axis {} is degenerate; fix its pairs",
                    stale.id
                );
                skipped.insert(stale.pairs_hash);
            }
        }
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basis(i: usize) -> Vec<f64> {
        let mut v = vec![0.0; DIMENSIONS];
        v[i] = 1.0;
        v
    }

    fn mix(parts: &[(usize, f64)]) -> Vec<f64> {
        let mut v = vec![0.0; DIMENSIONS];
        for &(i, w) in parts {
            v[i] += w;
        }
        unit(v).unwrap()
    }

    #[test]
    fn contrastive_axis_keeps_what_differs_and_scales_on_validation() {
        // Pairs share a topic (dim 5) and differ by the quality (dim 0).
        let build = vec![
            (mix(&[(5, 1.0), (0, 1.0)]), basis(5)),
            (mix(&[(6, 1.0), (0, 1.0)]), basis(6)),
        ];
        let validation = vec![(mix(&[(7, 1.0), (0, 1.0)]), basis(7))];
        let axis = compute_axis(&build, &validation, None).unwrap();
        assert!(axis.axis[0] > 0.9, "axis points along the quality");
        assert_eq!((axis.validation_wins, axis.validation_pairs), (1, 1));
        assert!(axis.clear_ref > axis.neutral_ref);
        assert!((dot(&axis.axis, &axis.axis) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn orthogonalized_axis_has_no_component_along_the_reference() {
        // The quality (dim 0) comes mixed with a general load (dim 1).
        let build = vec![(mix(&[(5, 1.0), (0, 1.0), (1, 1.0)]), basis(5))];
        let load = vec![(mix(&[(8, 1.0), (1, 1.0)]), basis(8))];
        let validation = vec![(mix(&[(7, 1.0), (0, 1.0)]), basis(7))];
        let plain = compute_axis(&build, &validation, None).unwrap();
        let clean = compute_axis(&build, &validation, Some(&load)).unwrap();
        let reference = direction(&load).unwrap();
        assert!(dot(&plain.axis, &reference) > 0.3);
        assert!(dot(&clean.axis, &reference).abs() < 1e-9);
        assert!(clean.axis[0] > plain.axis[0]);
    }

    #[test]
    fn degenerate_definitions_are_rejected() {
        let same = vec![(basis(3), basis(3))];
        assert_eq!(compute_axis(&same, &same, None), None);
        // An axis entirely along the reference collapses once orthogonalized.
        let along = vec![(basis(1), basis(2))];
        assert_eq!(compute_axis(&along, &along, Some(&along)), None);
        assert_eq!(compute_axis(&along, &[], None), None);
    }
}
