//! Requires a disposable database named `blog_test`:
//! `BLOG_TEST_DATABASE_URL=postgres://…/blog_test cargo test writing_atlas -- --ignored --test-threads=1`
//! Pair vectors are synthetic with known directions, so expected scores are exact.

use std::collections::HashSet;

use diesel::{
    connection::SimpleConnection,
    r2d2::ConnectionManager,
    sql_types::{Array, Float4, Integer, Text, Uuid as SqlUuid},
    PgConnection,
};
use diesel_migrations::MigrationHarness;

use super::super::dimensions;
use super::*;

/// Every dimension after the tiers migration (no drafts remain).
const SERVED: usize = 52;
const VALIDATED: [&str; 8] = [
    "emotional_load",
    "contentment",
    "insight",
    "doubt",
    "accomplishment",
    "future",
    "past",
    "narrative",
];

const MIGRATIONS: diesel_migrations::EmbeddedMigrations = diesel_migrations::embed_migrations!();

fn pool() -> DbPool {
    let url = std::env::var("BLOG_TEST_DATABASE_URL").expect("Set a disposable blog_test URL");
    assert_eq!(url::Url::parse(&url).unwrap().path(), "/blog_test");
    let pool = DbPool::builder()
        .max_size(2)
        .build(ConnectionManager::new(url))
        .unwrap();
    pool.get()
        .unwrap()
        .run_pending_migrations(MIGRATIONS)
        .unwrap();
    pool
}

fn vector(parts: &[(usize, f32)]) -> Vec<f32> {
    let mut v = vec![0.0f32; DIMENSIONS];
    for &(i, w) in parts {
        v[i] += w;
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.into_iter().map(|x| x / norm).collect()
}

#[derive(QueryableByName)]
struct PairRow {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Integer)]
    dim_position: i32,
    #[diesel(sql_type = Text)]
    dimension_id: String,
}

/// Quality of dimension at position p lives on basis p; each pair has its own
/// topic basis (100+, wrapping; the last basis stays free for an unrelated topic). Accomplishment's clear sentences also carry the
/// emotional load (basis 1), which orthogonalization must remove.
fn embed_all_pairs(conn: &mut PgConnection) {
    let pairs: Vec<PairRow> = diesel::sql_query(
        "SELECT p.id, d.position AS dim_position, p.dimension_id
         FROM atlas_dimension_pairs p JOIN atlas_dimensions d ON d.id = p.dimension_id
         ORDER BY p.id",
    )
    .load(conn)
    .unwrap();
    for (n, pair) in pairs.iter().enumerate() {
        // Topics wrap once there are more pairs than free coordinates.
        let topic = 100 + n % (DIMENSIONS - 101);
        let quality = pair.dim_position as usize;
        let mut clear = vec![(topic, 1.0), (quality, 1.0)];
        if pair.dimension_id == "accomplishment" {
            clear.push((1, 0.8));
        }
        diesel::sql_query(
            "UPDATE atlas_dimension_pairs SET clear_embedding = $2, neutral_embedding = $3, model_revision = $4
             WHERE id = $1",
        )
        .bind::<SqlUuid, _>(pair.id)
        .bind::<Array<Float4>, _>(vector(&clear))
        .bind::<Array<Float4>, _>(vector(&[(topic, 1.0)]))
        .bind::<Text, _>(MODEL_REVISION)
        .execute(conn)
        .unwrap();
    }
}

fn axis_of(conn: &mut PgConnection, id: &str) -> Vec<f32> {
    #[derive(QueryableByName)]
    struct A {
        #[diesel(sql_type = Array<Float4>)]
        axis: Vec<f32>,
    }
    diesel::sql_query(
        "SELECT axis FROM atlas_dimension_axes WHERE dimension_id = $1 AND model_revision = $2",
    )
    .bind::<Text, _>(id)
    .bind::<Text, _>(MODEL_REVISION)
    .get_result::<A>(conn)
    .unwrap()
    .axis
}

fn ids(response: &DimensionsResponse) -> Vec<&str> {
    response
        .dimensions
        .iter()
        .map(|d| d.meta.id.as_str())
        .collect()
}

#[test]
#[ignore = "Requires an explicitly configured disposable blog_test database"]
fn dimensions_are_data_and_scores_follow_the_axes() {
    let pool = pool();
    let mut conn = pool.get().unwrap();
    conn.batch_execute("DELETE FROM atlas_dimension_axes")
        .unwrap();
    embed_all_pairs(&mut conn);
    let mut skipped = HashSet::new();
    assert_eq!(
        dimensions::recompute_axes(&mut conn, &mut skipped).unwrap(),
        SERVED
    );
    assert!(dimensions::stale_dimensions(&mut conn).unwrap().is_empty());
    // Accomplishment is perpendicular to the emotional-load direction, and
    // still points mostly along its own quality.
    #[derive(QueryableByName)]
    struct V {
        #[diesel(sql_type = Array<Float4>)]
        clear_embedding: Vec<f32>,
        #[diesel(sql_type = Array<Float4>)]
        neutral_embedding: Vec<f32>,
    }
    let load: Vec<dimensions::Pair> = diesel::sql_query(
        "SELECT clear_embedding, neutral_embedding FROM atlas_dimension_pairs
         WHERE dimension_id = 'emotional_load' AND purpose = 'build'",
    )
    .load::<V>(&mut conn)
    .unwrap()
    .into_iter()
    .map(|v| {
        (
            dimensions::normalized(v.clear_embedding).unwrap(),
            dimensions::normalized(v.neutral_embedding).unwrap(),
        )
    })
    .collect();
    let load = dimensions::direction(&load).unwrap();
    let accomplishment = axis_of(&mut conn, "accomplishment");
    let along: f64 = accomplishment
        .iter()
        .zip(&load)
        .map(|(a, l)| f64::from(*a) * l)
        .sum();
    assert!(along.abs() < 1e-5, "emotional load removed: {along}");
    assert!(accomplishment[5] > 0.5);

    let (owner, journal, trace, draft) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    conn.batch_execute(&format!(
        "INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at,ai_features_enabled)
         VALUES('{owner}','{owner}@test.invalid','A','T','@{owner}','unused',NOW(),true);
         INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
         VALUES('{journal}','{owner}','J','','','USER_JOURNAL','ACTIVE');
         INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,trace_type,
             status,finalized_at,is_blank,updated_at)
         VALUES('{trace}','{owner}','{journal}','T','','Finalized body',NOW(),'USER_TRACE','FINALIZED',NOW(),false,NOW());
         INSERT INTO writing_atlases(user_id, enrollment_id) VALUES('{owner}', gen_random_uuid()) ON CONFLICT (user_id) DO NOTHING;"
    ))
    .unwrap();
    diesel::sql_query(
        "INSERT INTO trace_embeddings(trace_id,user_id,source_version,model_revision,embedding) VALUES($1,$2,1,$3,$4)",
    )
    .bind::<SqlUuid, _>(trace)
    .bind::<SqlUuid, _>(owner)
    .bind::<Text, _>(MODEL_REVISION)
    .bind::<Array<Float4>, _>(vector(&[(3, 1.0), (DIMENSIONS - 1, 1.0)])) // insight + an unrelated topic
    .execute(&mut conn)
    .unwrap();

    // Validated and exploratory dimensions, in their configured order.
    let response = read(&mut conn, owner, trace, None).unwrap();
    assert_eq!(response.dimensions.len(), SERVED);
    let validated: Vec<&str> = response
        .dimensions
        .iter()
        .filter(|d| d.meta.tier == "validated")
        .map(|d| d.meta.id.as_str())
        .collect();
    assert_eq!(validated, VALIDATED);
    assert!(response.draft_embedding.is_none());
    // Too few other traces for a percentile.
    assert!(response.dimensions.iter().all(|d| d.percentile.is_none()));
    let preview = read(&mut conn, owner, trace, Some("preview")).unwrap();
    assert_eq!(
        ids(&preview),
        [
            "emotional_load",
            "contentment",
            "accomplishment",
            "narrative"
        ]
    );
    assert!(preview
        .dimensions
        .iter()
        .all(|d| d.meta.display == "preview"));
    let valence = response
        .dimensions
        .iter()
        .find(|d| d.meta.id == "valence")
        .unwrap();
    assert_eq!(
        (valence.meta.family.as_str(), valence.meta.kind.as_str()),
        ("emotion", "bipolar")
    );
    assert!(valence.meta.tags.contains(&"valence".to_owned()));
    assert_eq!(
        (
            valence.meta.low_label.as_deref(),
            valence.meta.high_label.as_deref()
        ),
        (Some("Low mood"), Some("Upbeat mood"))
    );
    assert!(response.dimensions.iter().all(|d| {
        (d.meta.kind == "bipolar") == d.meta.low_label.is_some()
            && d.meta.low_label.is_some() == d.meta.high_label.is_some()
    }));
    let insight = &response.dimensions[2];
    assert!(insight.raw > 0.6 && insight.raw < 0.71, "{insight:?}");
    assert!(insight.reference_scaled > 0.9, "{insight:?}");
    assert!(response
        .dimensions
        .iter()
        .filter(|d| d.meta.id != "insight")
        .all(|d| d.raw.abs() < 1e-3));

    // A draft: pending until its projection exists, then scored the same way.
    let long = "brouillon ".repeat(80);
    conn.batch_execute(&format!(
        "INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,trace_type,status,is_blank,updated_at)
         VALUES('{draft}','{owner}','{journal}','Draft','','{long}',NOW(),'USER_TRACE','DRAFT',false,NOW())"
    ))
    .unwrap();
    let pending = read(&mut conn, owner, draft, None).unwrap();
    assert!(pending.dimensions.is_empty());
    assert_eq!(pending.draft_embedding.as_ref().unwrap().status, "pending");
    diesel::sql_query(
        "UPDATE atlas_embedding_sources SET embedding = $2, embedded_hash = requested_hash, model_revision = $3,
             embedded_at = NOW(), due_at = NULL WHERE draft_trace_id = $1",
    )
    .bind::<SqlUuid, _>(draft)
    .bind::<Array<Float4>, _>(vector(&[(4, 1.0)]))
    .bind::<Text, _>(MODEL_REVISION)
    .execute(&mut conn)
    .unwrap();
    let ready = read(&mut conn, owner, draft, None).unwrap();
    assert_eq!(ready.draft_embedding.as_ref().unwrap().status, "ready");
    let doubt = ready
        .dimensions
        .iter()
        .find(|d| d.meta.id == "doubt")
        .unwrap();
    assert!(doubt.raw > 0.9 && doubt.reference_scaled > 0.9, "{doubt:?}");

    // Editing a sentence withdraws the axis until it is re-embedded and rebuilt.
    conn.batch_execute(
        "UPDATE atlas_dimension_pairs SET clear_text = clear_text || ' (éditée)'
         WHERE dimension_id = 'insight' AND purpose = 'build' AND position = 1",
    )
    .unwrap();
    assert!(!ids(&read(&mut conn, owner, trace, None).unwrap()).contains(&"insight"));
    assert!(dimensions::pending_pairs(&mut conn, 10).unwrap().len() == 1);
    embed_all_pairs(&mut conn);
    assert_eq!(
        dimensions::recompute_axes(&mut conn, &mut skipped).unwrap(),
        1
    );
    assert!(ids(&read(&mut conn, owner, trace, None).unwrap()).contains(&"insight"));
    conn.batch_execute(
        "UPDATE atlas_dimension_pairs SET clear_text = replace(clear_text, ' (éditée)', '')
         WHERE dimension_id = 'insight'",
    )
    .unwrap();
    embed_all_pairs(&mut conn);
    dimensions::recompute_axes(&mut conn, &mut skipped).unwrap();

    // The example sentences explain a dimension.
    let insight = dimension_detail(&mut conn, owner, "insight").unwrap();
    assert_eq!(insight.examples.len(), 28, "served and round-4 pairs");
    assert_eq!(insight.examples[0].purpose, "build");
    assert!(insight.examples[0]
        .clear_text
        .starts_with("Je comprends maintenant"));
    assert_eq!(insight.meta.tier, "validated");
    assert_eq!(
        dimension_detail(&mut conn, owner, "nope")
            .unwrap_err()
            .status_code,
        404
    );

    // Status is data: a draft is not served, an exploratory one is.
    conn.batch_execute("UPDATE atlas_dimensions SET status = 'draft' WHERE id = 'planning'")
        .unwrap();
    assert!(!ids(&read(&mut conn, owner, trace, None).unwrap()).contains(&"planning"));
    conn.batch_execute("UPDATE atlas_dimensions SET status = 'exploratory' WHERE id = 'planning'")
        .unwrap();
    assert!(ids(&read(&mut conn, owner, trace, None).unwrap()).contains(&"planning"));

    // Percentiles and rankings, where vector search exists.
    if vector_search_enabled(&mut conn).unwrap() {
        for k in 0..12 {
            let peer = Uuid::new_v4();
            conn.batch_execute(&format!(
                "INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,trace_type,
                     status,finalized_at,is_blank,updated_at)
                 VALUES('{peer}','{owner}','{journal}','P{k}','','Peer body',NOW(),'USER_TRACE','FINALIZED',
                        NOW() - interval '{} days',false,NOW())",
                if k < 6 { 60 } else { 0 }
            ))
            .unwrap();
            diesel::sql_query(
                "INSERT INTO trace_embeddings(trace_id,user_id,source_version,model_revision,embedding) VALUES($1,$2,1,$3,$4)",
            )
            .bind::<SqlUuid, _>(peer)
            .bind::<SqlUuid, _>(owner)
            .bind::<Text, _>(MODEL_REVISION)
            .bind::<Array<Float4>, _>(vector(&[(3, 0.05 * k as f32), (998, 1.0)]))
            .execute(&mut conn)
            .unwrap();
        }
        let scored = read(&mut conn, owner, trace, None).unwrap();
        let insight = scored
            .dimensions
            .iter()
            .find(|d| d.meta.id == "insight")
            .unwrap();
        assert_eq!(insight.percentile, Some(100), "{insight:?}");
        let top = top_traces(&mut conn, owner, "insight", true, 3, None).unwrap();
        assert_eq!(top.traces_scored, 13);
        assert_eq!(top.items[0].trace_id, trace);
        assert!(top.items.windows(2).all(|w| w[0].raw >= w[1].raw));
        let low = top_traces(&mut conn, owner, "insight", false, 1, None).unwrap();
        assert_eq!(low.items[0].title.as_deref(), Some("P0"));
        assert_eq!(top.items[0].percentile, Some(100));
        assert_eq!(low.items[0].percentile, Some(0));
        assert_eq!(top.traces_in_range, 13);

        // Within a period: P0..P5 were finalized 60 days ago.
        let old_day = (Utc::now() - chrono::Duration::days(60)).date_naive();
        let period = Period {
            from: Some(old_day - chrono::Days::new(1)),
            to: Some(old_day + chrono::Days::new(1)),
            timezone: chrono_tz::UTC,
        };
        let month = top_traces(&mut conn, owner, "insight", true, 50, Some(&period)).unwrap();
        assert_eq!(
            (
                month.traces_scored,
                month.traces_in_range,
                month.items.len()
            ),
            (13, 6, 6)
        );
        assert_eq!(month.items[0].title.as_deref(), Some("P5"));
        // Percentiles stay relative to all traces, not to the period.
        assert_eq!(month.items[0].percentile, Some(42));
        let empty = Period {
            from: Some(old_day - chrono::Days::new(10)),
            to: Some(old_day - chrono::Days::new(5)),
            timezone: chrono_tz::UTC,
        };
        let none = top_traces(&mut conn, owner, "insight", true, 5, Some(&empty)).unwrap();
        assert_eq!(
            (none.traces_scored, none.traces_in_range, none.items.len()),
            (13, 0, 0)
        );

        // Timeline: two months, the older one holds P0..P5 (the lowest), the
        // current one the trace and P6..P11.
        let query: timeline::TimelineQuery = serde_json::from_value(serde_json::json!({
            "bucket": "month", "timezone": "UTC", "ids": "insight,doubt",
            "from": (Utc::now() - chrono::Duration::days(60)).date_naive(),
        }))
        .unwrap();
        let tl =
            serde_json::to_value(timeline::read_timeline(&mut conn, owner, query, None).unwrap())
                .unwrap();
        assert_eq!(tl["traces_scored"], 13);
        let rows = tl["dimensions"].as_array().unwrap();
        assert_eq!((rows.len(), rows[0]["id"].as_str()), (2, Some("insight")));
        let counts: Vec<u64> = tl["counts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_u64().unwrap())
            .collect();
        assert_eq!(counts.iter().sum::<u64>(), 13, "{tl}");
        assert_eq!((counts[0], *counts.last().unwrap()), (6, 7), "{tl}");
        let cells = rows[0]["cells"].as_array().unwrap();
        let (old, now) = (
            cells[0]["percentile"].as_f64().unwrap(),
            cells.last().unwrap()["percentile"].as_f64().unwrap(),
        );
        assert!(old < 50.0 && now > 50.0, "{tl}");
        assert_eq!(cells.last().unwrap()["peak_trace_id"], trace.to_string());
        let bad: timeline::TimelineQuery =
            serde_json::from_value(serde_json::json!({"ids": "insight,nope"})).unwrap();
        assert_eq!(
            timeline::read_timeline(&mut conn, owner, bad, None)
                .unwrap_err()
                .status_code,
            400
        );

        // Summary of one dimension.
        let query: timeline::SummaryQuery =
            serde_json::from_value(serde_json::json!({"timezone": "UTC"})).unwrap();
        let sum = serde_json::to_value(
            timeline::read_summary(&mut conn, owner, "insight", query).unwrap(),
        )
        .unwrap();
        assert_eq!(sum["traces_scored"], 13);
        assert_eq!(sum["dimension"]["id"], "insight");
        assert_eq!(sum["recent"]["recent"]["n"], 7, "{sum}");
        assert_eq!(sum["recent"]["earlier"]["n"], 6, "{sum}");
        assert!(
            sum["recent"]["recent"]["percentile"].as_f64()
                > sum["recent"]["earlier"]["percentile"].as_f64()
        );
        let hist: u64 = sum["distribution"]["histogram_counts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_u64().unwrap())
            .sum();
        assert_eq!(hist, 13);
        let series_n: u64 = sum["series"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["n"].as_u64())
            .sum();
        assert_eq!(series_n, 13, "{sum}");
        let query: timeline::SummaryQuery = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(
            timeline::read_summary(&mut conn, owner, "nope", query)
                .unwrap_err()
                .status_code,
            404
        );
        assert_eq!(
            top_traces(&mut conn, owner, "nope", true, 3, None)
                .unwrap_err()
                .status_code,
            404
        );
    }

    // Access rules.
    assert_eq!(
        read(&mut conn, Uuid::new_v4(), trace, None)
            .unwrap_err()
            .status_code,
        404
    );
    conn.batch_execute(&format!(
        "UPDATE users SET ai_features_enabled = false WHERE id = '{owner}'"
    ))
    .unwrap();
    assert!(!read(&mut conn, owner, trace, None)
        .unwrap()
        .dimensions
        .is_empty());
    conn.batch_execute(&format!(
        "UPDATE users SET ai_features_enabled_by_admin = false WHERE id = '{owner}'"
    ))
    .unwrap();
    assert_eq!(
        read(&mut conn, owner, trace, None).unwrap_err().status_code,
        403
    );
}
