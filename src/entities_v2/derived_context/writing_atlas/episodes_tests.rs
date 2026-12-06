//! Requires a disposable database named `blog_test` and a Python with the worker's
//! requirements (the real `episodes` operation runs; no model is loaded):
//! `BLOG_TEST_DATABASE_URL=postgres://…/blog_test PYTHON=…/bin/python
//!  cargo test --lib writing_atlas::episodes -- --ignored --test-threads=1`

use std::{path::PathBuf, time::Duration};

use chrono::{NaiveDate, NaiveDateTime};
use diesel::sql_types::{BigInt, Bool, Nullable, Text};
use diesel::{connection::SimpleConnection, prelude::*, r2d2::ConnectionManager, PgConnection};
use diesel_migrations::MigrationHarness;
use tokio::time::Instant;
use uuid::Uuid;

use super::{detail, list, run_pending, EpisodesStatus, MODEL_REVISION};
use crate::{
    db::DbPool,
    entities_v2::{
        derived_context::writing_atlas::processor::{Mode, Options},
        trace::NewTrace,
    },
};

const MIGRATIONS: diesel_migrations::EmbeddedMigrations = diesel_migrations::embed_migrations!();

fn pool() -> DbPool {
    let url = std::env::var("BLOG_TEST_DATABASE_URL").expect("Set a disposable blog_test URL");
    assert_eq!(url::Url::parse(&url).unwrap().path(), "/blog_test");
    let pool = DbPool::builder()
        .max_size(4)
        .build(ConnectionManager::new(url))
        .unwrap();
    pool.get()
        .unwrap()
        .run_pending_migrations(MIGRATIONS)
        .unwrap();
    pool
}

/// Deterministic pseudo-random numbers without a dependency.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % 2_000_001) as f32 / 1_000_000.0 - 1.0
    }

    fn vector(&mut self) -> Vec<f32> {
        (0..1024).map(|_| self.next()).collect()
    }
}

fn unit(v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.into_iter().map(|x| x / n).collect()
}

fn mix(subject: &[f32], noise: &mut Noise, amount: f32) -> Vec<f32> {
    let n = unit(noise.vector());
    unit(subject.iter().zip(n).map(|(s, n)| s + amount * n).collect())
}

struct Fixture {
    pool: DbPool,
    owner: Uuid,
    journal: Uuid,
    start: NaiveDate,
}

impl Fixture {
    /// A finalized trace written `day` days after the start, with one passage.
    fn trace(&self, conn: &mut PgConnection, day: i64, vector: &[f32]) -> Uuid {
        let content = format!("Entry of day {day}. Some words about what happened that day.");
        let at: NaiveDateTime = (self.start + chrono::Duration::days(day))
            .and_hms_opt(20, 0, 0)
            .unwrap();
        let id = NewTrace::new(
            format!("Day {day}"),
            "".into(),
            content.clone(),
            at,
            self.owner,
            self.journal,
        )
        .create_imported(at, &self.pool)
        .unwrap()
        .id;
        let vector = format!(
            "{{{}}}",
            vector
                .iter()
                .map(f32::to_string)
                .collect::<Vec<_>>()
                .join(",")
        );
        conn.batch_execute(&format!(
            "INSERT INTO trace_embeddings(trace_id, user_id, source_version, model_revision, embedding)
               SELECT id, user_id, version_integer, '{MODEL_REVISION}', '{vector}' FROM traces WHERE id = '{id}';
             INSERT INTO trace_passages(trace_id, ordinal, user_id, char_start, char_end, token_count, embedding)
               VALUES ('{id}', 0, '{}', 0, {}, 12, '{vector}');",
            self.owner,
            content.chars().count()
        ))
        .unwrap();
        id
    }
}

#[derive(QueryableByName)]
struct State {
    #[diesel(sql_type = BigInt)]
    revision: i64,
    #[diesel(sql_type = Nullable<Text>)]
    sealed_before: Option<String>,
}

fn state(conn: &mut PgConnection, owner: Uuid) -> State {
    diesel::sql_query(
        "SELECT revision, sealed_before::text AS sealed_before FROM atlas_episode_state WHERE user_id = $1",
    )
    .bind::<diesel::sql_types::Uuid, _>(owner)
    .get_result(conn)
    .unwrap()
}

#[derive(QueryableByName)]
struct EpisodeRow {
    #[diesel(sql_type = diesel::sql_types::Uuid)]
    id: Uuid,
    #[diesel(sql_type = Bool)]
    sealed: bool,
    #[diesel(sql_type = diesel::sql_types::Array<diesel::sql_types::Uuid>)]
    trace_ids: Vec<Uuid>,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
}

fn episodes(conn: &mut PgConnection, owner: Uuid) -> Vec<EpisodeRow> {
    diesel::sql_query(
        "SELECT id, sealed, trace_ids, title FROM atlas_episodes WHERE user_id = $1 ORDER BY started_on",
    )
    .bind::<diesel::sql_types::Uuid, _>(owner)
    .load(conn)
    .unwrap()
}

/// The episode holding most of `traces`, if one holds at least `n` of them.
fn holding<'a>(rows: &'a [EpisodeRow], traces: &[Uuid], n: usize) -> Option<&'a EpisodeRow> {
    rows.iter()
        .max_by_key(|e| traces.iter().filter(|t| e.trace_ids.contains(t)).count())
        .filter(|e| traces.iter().filter(|t| e.trace_ids.contains(t)).count() >= n)
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Requires an explicitly configured disposable blog_test database and worker Python"]
async fn episodes_are_found_sealed_kept_and_forgotten() {
    let pool = pool();
    let mut conn = pool.get().unwrap();
    conn.batch_execute("DELETE FROM writing_atlases;").unwrap();
    let (owner, journal) = (Uuid::new_v4(), Uuid::new_v4());
    conn.batch_execute(&format!(
        "INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at,ai_features_enabled)
         VALUES('{owner}','{owner}@test.invalid','A','T','@{owner}','unused',NOW(),true);
         INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
         VALUES('{journal}','{owner}','J','','','USER_JOURNAL','ACTIVE');
         INSERT INTO writing_atlases(user_id, enrollment_id) VALUES('{owner}', gen_random_uuid())
         ON CONFLICT (user_id) DO NOTHING;"
    ))
    .unwrap();
    let fx = Fixture {
        pool: pool.clone(),
        owner,
        journal,
        start: NaiveDate::from_ymd_opt(2025, 1, 6).unwrap(),
    };
    // One entry a week for 45 weeks (sparse: 42-day window, episodes of 3+ traces).
    // Subject A in weeks 0-5, subject B in weeks 30-35, unrelated entries otherwise.
    let mut noise = Noise(0x9e3779b97f4a7c15);
    let (a, b) = (unit(noise.vector()), unit(noise.vector()));
    let mut ids = Vec::new();
    for week in 0..45 {
        let vector = match week {
            0..=5 => mix(&a, &mut noise, 0.6),
            30..=35 => mix(&b, &mut noise, 0.6),
            _ => unit(noise.vector()),
        };
        ids.push(fx.trace(&mut conn, week * 7, &vector));
    }
    let (sa, sb) = (ids[0..6].to_vec(), ids[30..36].to_vec());
    let opts = Options {
        budget: Duration::from_secs(120),
        python: PathBuf::from(std::env::var("PYTHON").unwrap_or_else(|_| "python3".into())),
        script: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("workers/writing_atlas/worker.py"),
        model_dir: std::env::temp_dir(),
        mode: Mode::GroupOnly,
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut compute = None;
    assert_eq!(
        run_pending(&mut conn, &opts, &mut compute, deadline)
            .await
            .unwrap(),
        1
    );

    let found = episodes(&mut conn, owner);
    let first_a = holding(&found, &sa, 5).expect("subject A is one episode");
    let first_b = holding(&found, &sb, 5).expect("subject B is one episode");
    // Newest entry on day 308: nothing after it can reach back before day 308 - 3x42 = 182.
    assert!(first_a.sealed && !first_b.sealed);
    assert_eq!(
        state(&mut conn, owner).sealed_before.as_deref(),
        Some("2025-07-07")
    );
    let (a_id, b_id) = (first_a.id, first_b.id);

    let response = list(&mut conn, owner).unwrap();
    assert!(matches!(response.status, EpisodesStatus::Ready));
    assert_eq!(response.time_scale_days, Some(42));
    assert!(response.episodes.iter().all(|e| e.preview.is_some()));
    let shown = detail(&mut conn, owner, b_id).unwrap();
    assert!(
        shown.traces.len() >= 5
            && shown
                .traces
                .iter()
                .all(|t| t.passages[0].excerpt.starts_with("Entry of day"))
    );

    // Nothing changed: nothing to do.
    assert_eq!(
        run_pending(&mut conn, &opts, &mut compute, deadline)
            .await
            .unwrap(),
        0
    );

    // A new entry recomputes only the open window: A is kept as it was, B continues.
    conn.batch_execute(&format!(
        "UPDATE atlas_episodes SET title = 'Kept' WHERE id = '{a_id}'"
    ))
    .unwrap();
    fx.trace(&mut conn, 315, &unit(noise.vector()));
    assert_eq!(
        run_pending(&mut conn, &opts, &mut compute, deadline)
            .await
            .unwrap(),
        1
    );
    let found = episodes(&mut conn, owner);
    let kept = found
        .iter()
        .find(|e| e.id == a_id)
        .expect("sealed episode kept");
    assert_eq!(kept.title.as_deref(), Some("Kept"));
    assert_eq!(
        holding(&found, &sb, 5).unwrap().id,
        b_id,
        "continued episode keeps its id"
    );

    // Generated text needs AI agreement.
    conn.batch_execute(&format!(
        "UPDATE users SET ai_features_enabled = false WHERE id = '{owner}'"
    ))
    .unwrap();
    assert!(episodes(&mut conn, owner).iter().all(|e| e.title.is_none()));

    // A trace that leaves the Atlas hides its episodes at once, and the past is recomputed.
    let revision = state(&mut conn, owner).revision;
    conn.batch_execute(&format!(
        "UPDATE traces SET is_blank = true WHERE id = '{}'",
        sa[0]
    ))
    .unwrap();
    assert!(episodes(&mut conn, owner).iter().all(|e| e.id != a_id));
    let after = state(&mut conn, owner);
    assert!(after.revision > revision && after.sealed_before.is_none());
    assert_eq!(
        run_pending(&mut conn, &opts, &mut compute, deadline)
            .await
            .unwrap(),
        1
    );
    assert!(holding(&episodes(&mut conn, owner), &sa[1..], 4).is_some());

    // A backdated entry changes the settled past: everything is recomputed.
    let before = state(&mut conn, owner).sealed_before.clone().unwrap();
    fx.trace(&mut conn, 14, &mix(&a, &mut noise, 0.6));
    assert_eq!(
        run_pending(&mut conn, &opts, &mut compute, deadline)
            .await
            .unwrap(),
        1
    );
    let found = episodes(&mut conn, owner);
    assert!(
        holding(&found, &sa[1..], 4).unwrap().trace_ids.len() >= 6,
        "the backdated entry joins A"
    );
    assert_eq!(state(&mut conn, owner).sealed_before.unwrap(), before);
    if let Some(compute) = compute {
        compute.finish().await;
    }
}

#[test]
#[ignore = "Requires an explicitly configured disposable blog_test database"]
fn little_writing_lists_entries_instead() {
    let pool = pool();
    let mut conn = pool.get().unwrap();
    let owner = Uuid::new_v4();
    conn.batch_execute(&format!(
        "INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at,ai_features_enabled)
         VALUES('{owner}','{owner}@test.invalid','A','T','@{owner}','unused',NOW(),false);
         INSERT INTO writing_atlases(user_id, enrollment_id) VALUES('{owner}', gen_random_uuid())
         ON CONFLICT (user_id) DO NOTHING;
         INSERT INTO atlas_episode_state(user_id, revision, computed_revision, params_version, status)
         VALUES('{owner}', 1, 1, '{}', 'TOO_FEW_TRACES');",
        super::PARAMS_VERSION
    ))
    .unwrap();
    let response = list(&mut conn, owner).unwrap();
    assert!(matches!(response.status, EpisodesStatus::TooFewTraces));
    assert!(response.episodes.is_empty());
    assert!(
        list(&mut conn, Uuid::new_v4()).is_err(),
        "no Atlas: unavailable"
    );
}
