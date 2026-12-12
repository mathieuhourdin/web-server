//! Requires a disposable database named `blog_test`:
//! `BLOG_TEST_DATABASE_URL=postgres://…/blog_test cargo test writing_atlas::embedding_worker -- --ignored --test-threads=1`
//! The end-to-end test uses a stub Python child instead of BGE-M3.

use std::{path::PathBuf, time::Duration};

use chrono::{DateTime, Utc};
use diesel::{
    connection::SimpleConnection, prelude::*, r2d2::ConnectionManager, sql_types::*, PgConnection,
};
use diesel_migrations::MigrationHarness;
use uuid::Uuid;

use super::{
    super::persist,
    super::processor::{Mode, Options},
    super::sources,
    pass, Model, WorkerConfig,
};
use crate::{db::DbPool, entities_v2::trace::NewTrace};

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

fn user(conn: &mut PgConnection) -> (Uuid, Uuid) {
    let (user, journal) = (Uuid::new_v4(), Uuid::new_v4());
    conn.batch_execute(&format!(
        "INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at,ai_features_enabled)
         VALUES('{user}','{user}@test.invalid','A','T','@{user}','unused',NOW(),true);
         INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
         VALUES('{journal}','{user}','J','','','USER_JOURNAL','ACTIVE');"
    ))
    .unwrap();
    (user, journal)
}

/// Only one draft per journal is allowed, so tests with several drafts add journals.
fn add_journal(conn: &mut PgConnection, user: Uuid) -> Uuid {
    let journal = Uuid::new_v4();
    conn.batch_execute(&format!(
        "INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
         VALUES('{journal}','{user}','J','','','USER_JOURNAL','ACTIVE');"
    ))
    .unwrap();
    journal
}

fn text(seed: &str, chars: usize) -> String {
    seed.chars().cycle().take(chars).collect()
}

fn draft(pool: &DbPool, user: Uuid, journal: Uuid, content: &str) -> Uuid {
    NewTrace::new(
        "Draft".into(),
        "".into(),
        content.into(),
        Utc::now().naive_utc(),
        user,
        journal,
    )
    .create(pool)
    .unwrap()
    .id
}

/// Goes through the shared committed-write path, like an autosave.
fn edit(pool: &DbPool, id: Uuid, content: &str) {
    let mut trace = crate::entities_v2::trace::Trace::find_full_trace(id, pool).unwrap();
    trace.content = content.into();
    trace.update(pool).unwrap();
}

#[derive(QueryableByName, Debug)]
struct Row {
    #[diesel(sql_type = diesel::sql_types::Uuid)]
    id: Uuid,
    #[diesel(sql_type = diesel::sql_types::Uuid)]
    user_id: Uuid,
    #[diesel(sql_type = Text)]
    requested_hash: String,
    #[diesel(sql_type = Nullable<Text>)]
    embedded_hash: Option<String>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    due_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    last_started_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    retry_after: Option<DateTime<Utc>>,
    #[diesel(sql_type = Integer)]
    attempt_count: i32,
    #[diesel(sql_type = Bool)]
    has_vector: bool,
}

fn row(conn: &mut PgConnection, column: &str, id: Uuid) -> Option<Row> {
    diesel::sql_query(format!(
        "SELECT id, user_id, requested_hash, embedded_hash, due_at, last_started_at, retry_after,
            attempt_count, embedding IS NOT NULL AS has_vector
         FROM atlas_embedding_sources WHERE {column} = $1"
    ))
    .bind::<diesel::sql_types::Uuid, _>(id)
    .get_result(conn)
    .optional()
    .unwrap()
}

/// Claims only this test's row, at an explicit clock.
fn claim_one(conn: &mut PgConnection, id: Uuid, now: DateTime<Utc>) -> Option<sources::Claim> {
    let claims = sources::claim(conn, now, 1000, 60).unwrap();
    let mut mine = None;
    for claim in claims {
        if claim.id == id {
            mine = Some(claim);
        } else {
            sources::release(conn, &claim).unwrap();
        }
    }
    mine
}

fn vector() -> Vec<f32> {
    vec![0.01; 1024]
}

fn close(a: DateTime<Utc>, b: DateTime<Utc>) -> bool {
    (a - b).num_seconds().abs() <= 5
}

#[test]
#[ignore = "Requires an explicitly configured disposable blog_test database"]
fn drafts_use_a_leading_update_and_a_cooldown_without_debounce() {
    let pool = pool();
    let mut conn = pool.get().unwrap();
    let (owner, journal) = user(&mut conn);
    let cooldown = chrono::Duration::minutes(10);

    // Below the threshold: no job.
    let id = draft(&pool, owner, journal, &text("short ", 499));
    assert!(row(&mut conn, "draft_trace_id", id).is_none());

    // First qualifying save: due immediately.
    edit(&pool, id, &text("alpha ", 600));
    let first = row(&mut conn, "draft_trace_id", id).unwrap();
    assert!(close(first.due_at.unwrap(), Utc::now()) && !first.has_vector);

    let t0 = Utc::now();
    let claim = claim_one(&mut conn, first.id, t0).unwrap();
    let input = sources::load(&mut conn, std::slice::from_ref(&claim))
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(input.input_hash, first.requested_hash);

    // An edit during inference waits for the cooldown boundary.
    edit(&pool, id, &text("beta ", 700));
    let during = row(&mut conn, "draft_trace_id", id).unwrap();
    let boundary = during.last_started_at.unwrap() + cooldown;
    assert_eq!(during.due_at, Some(boundary));

    // The older result still saves, without clearing the newer request.
    assert!(sources::save(&mut conn, &claim, &input, vector(), Utc::now()).unwrap());
    let saved = row(&mut conn, "draft_trace_id", id).unwrap();
    assert_eq!(
        saved.embedded_hash.as_deref(),
        Some(first.requested_hash.as_str())
    );
    assert_ne!(saved.requested_hash, first.requested_hash);
    assert_eq!(saved.due_at, Some(boundary));

    // Continuous autosaves: one row, due date never postponed.
    for n in 0..5 {
        edit(&pool, id, &text(&format!("gamma{n} "), 800));
        assert_eq!(
            row(&mut conn, "draft_trace_id", id).unwrap().due_at,
            Some(boundary)
        );
    }
    assert!(claim_one(&mut conn, saved.id, t0 + chrono::Duration::minutes(5)).is_none());
    let later = boundary + chrono::Duration::seconds(1);
    let claim = claim_one(&mut conn, saved.id, later).unwrap();
    let input = sources::load(&mut conn, std::slice::from_ref(&claim))
        .unwrap()
        .pop()
        .unwrap();
    assert!(sources::save(&mut conn, &claim, &input, vector(), later).unwrap());
    assert_eq!(row(&mut conn, "draft_trace_id", id).unwrap().due_at, None);

    // No more edits: no periodic work. An unchanged save stays idle.
    edit(&pool, id, &text("gamma4 ", 800));
    assert_eq!(row(&mut conn, "draft_trace_id", id).unwrap().due_at, None);
    assert!(claim_one(&mut conn, saved.id, later + chrono::Duration::hours(2)).is_none());

    // Returning to the embedded text clears pending work.
    edit(&pool, id, &text("delta ", 800));
    assert!(row(&mut conn, "draft_trace_id", id)
        .unwrap()
        .due_at
        .is_some());
    edit(&pool, id, &text("gamma4 ", 800));
    assert_eq!(row(&mut conn, "draft_trace_id", id).unwrap().due_at, None);

    // Dropping below the threshold removes the private vector.
    edit(&pool, id, &text("tiny ", 100));
    assert!(row(&mut conn, "draft_trace_id", id).is_none());
}

#[test]
#[ignore = "Requires an explicitly configured disposable blog_test database"]
fn stale_claims_and_invalidated_sources_never_write() {
    let pool = pool();
    let mut conn = pool.get().unwrap();
    let (owner, journal) = user(&mut conn);
    let id = draft(&pool, owner, journal, &text("lease ", 900));
    let source = row(&mut conn, "draft_trace_id", id).unwrap().id;

    // An expired lease is reclaimed; the old completion is discarded.
    let now = Utc::now();
    let stale = claim_one(&mut conn, source, now).unwrap();
    let stale_input = sources::load(&mut conn, std::slice::from_ref(&stale))
        .unwrap()
        .pop()
        .unwrap();
    assert!(claim_one(&mut conn, source, now + chrono::Duration::seconds(30)).is_none());
    let fresh = claim_one(&mut conn, source, now + chrono::Duration::seconds(61)).unwrap();
    assert!(fresh.recovered);
    assert!(!sources::save(&mut conn, &stale, &stale_input, vector(), now).unwrap());
    let fresh_input = sources::load(&mut conn, std::slice::from_ref(&fresh))
        .unwrap()
        .pop()
        .unwrap();

    // Finalization removes the draft vector; a pending result can't recreate it.
    conn.batch_execute(&format!(
        "UPDATE traces SET status='FINALIZED', finalized_at=NOW() WHERE id='{id}'"
    ))
    .unwrap();
    assert!(row(&mut conn, "draft_trace_id", id).is_none());
    assert!(!sources::save(&mut conn, &fresh, &fresh_input, vector(), now).unwrap());
    assert!(row(&mut conn, "draft_trace_id", id).is_none());

    // Journal encryption, trace encryption and AI opt-out invalidate too.
    let a = draft(&pool, owner, journal, &text("journal ", 900));
    assert!(row(&mut conn, "draft_trace_id", a).is_some());
    conn.batch_execute(&format!(
        "UPDATE journals SET is_encrypted=true WHERE id='{journal}'"
    ))
    .unwrap();
    assert!(row(&mut conn, "draft_trace_id", a).is_none());

    let (other, other_journal) = user(&mut conn);
    let b = draft(&pool, other, other_journal, &text("encrypt ", 900));
    let second_journal = add_journal(&mut conn, other);
    let c = draft(&pool, other, second_journal, &text("consent ", 900));
    let c_row = row(&mut conn, "draft_trace_id", c).unwrap();
    assert_eq!(c_row.user_id, other);
    let c_claim = claim_one(&mut conn, c_row.id, Utc::now()).unwrap();
    let c_input = sources::load(&mut conn, std::slice::from_ref(&c_claim))
        .unwrap()
        .pop()
        .unwrap();
    conn.batch_execute(&format!(
        "UPDATE traces SET is_encrypted=true, encryption_metadata='{{}}' WHERE id='{b}'"
    ))
    .unwrap();
    assert!(row(&mut conn, "draft_trace_id", b).is_none());
    conn.batch_execute(&format!(
        "UPDATE users SET ai_features_enabled=false WHERE id='{other}'"
    ))
    .unwrap();
    assert!(row(&mut conn, "draft_trace_id", c).is_none());
    assert!(!sources::save(&mut conn, &c_claim, &c_input, vector(), Utc::now()).unwrap());
    // Saves while opted out don't enqueue.
    edit(&pool, c, &text("still out ", 950));
    assert!(row(&mut conn, "draft_trace_id", c).is_none());
}

#[test]
#[ignore = "Requires an explicitly configured disposable blog_test database"]
fn failures_back_off_keep_the_vector_and_stop_after_a_bound() {
    let pool = pool();
    let mut conn = pool.get().unwrap();
    let (owner, journal) = user(&mut conn);
    let id = draft(&pool, owner, journal, &text("retry ", 900));
    let source = row(&mut conn, "draft_trace_id", id).unwrap().id;
    let mut now = Utc::now();
    for attempt in 1..=sources::MAX_ATTEMPTS {
        let claim = claim_one(&mut conn, source, now).expect("retry is due");
        assert!(sources::fail(&mut conn, &claim, now).unwrap());
        let r = row(&mut conn, "draft_trace_id", id).unwrap();
        assert_eq!(r.attempt_count, attempt);
        // Draft retries respect the per-draft cooldown.
        assert!(
            r.retry_after.unwrap() >= r.last_started_at.unwrap() + chrono::Duration::minutes(10)
        );
        now = r.retry_after.unwrap() + chrono::Duration::seconds(1);
    }
    let r = row(&mut conn, "draft_trace_id", id).unwrap();
    assert_eq!(r.due_at, None, "permanent failure of this input");
    assert!(claim_one(&mut conn, source, now + chrono::Duration::days(1)).is_none());
    // A new meaningful input is retried again.
    edit(&pool, id, &text("retry anew ", 900));
    let r = row(&mut conn, "draft_trace_id", id).unwrap();
    assert_eq!((r.attempt_count, r.retry_after), (0, None));
    assert!(r.due_at.is_some());
}

/// Two finalized traces linked by a continuation form one thread.
fn thread(pool: &DbPool, conn: &mut PgConnection, owner: Uuid, journal: Uuid) -> (Uuid, Uuid) {
    let make = || {
        NewTrace::new(
            "T".into(),
            "".into(),
            "Finalized body.".into(),
            Utc::now().naive_utc(),
            owner,
            journal,
        )
    };
    let a = make().create_finalized(pool).unwrap();
    let mut b = make().create_finalized(pool).unwrap();
    b.continues_trace_id = Some(a.id);
    let b = b.update(pool).unwrap();
    #[derive(QueryableByName)]
    struct Id {
        #[diesel(sql_type = diesel::sql_types::Uuid)]
        id: Uuid,
    }
    let id = diesel::sql_query("SELECT id FROM writing_threads WHERE user_id = $1")
        .bind::<diesel::sql_types::Uuid, _>(owner)
        .get_result::<Id>(conn)
        .unwrap()
        .id;
    (id, b.id)
}

fn publish(pool: &DbPool, conn: &mut PgConnection, thread: Uuid, summary: &str) -> bool {
    use crate::entities_v2::working_memory::writing_thread::persist as threads;
    // Make only this thread claimable, then go through the real accept path.
    conn.batch_execute(&format!(
        "UPDATE writing_threads SET generation_status='PENDING', generation_due_at=NOW() - INTERVAL '1 hour'
         WHERE id='{thread}'"
    ))
    .unwrap();
    loop {
        let claimed = threads::claim(pool).unwrap().expect("a thread is due");
        if claimed.id == thread {
            return threads::finish(&claimed, "Title", Some("Question?"), summary, &[], pool)
                .unwrap();
        }
        threads::fail(&claimed, "FAILED", "not this test", pool).unwrap();
    }
}

#[test]
#[ignore = "Requires an explicitly configured disposable blog_test database"]
fn thread_summaries_queue_only_accepted_revisions() {
    let pool = pool();
    let mut conn = pool.get().unwrap();
    let (owner, journal) = user(&mut conn);
    let (thread_id, member) = thread(&pool, &mut conn, owner, journal);
    assert!(
        row(&mut conn, "writing_thread_id", thread_id).is_none(),
        "no summary yet"
    );

    assert!(publish(&pool, &mut conn, thread_id, "Journey one."));
    let r = row(&mut conn, "writing_thread_id", thread_id).unwrap();
    assert!(close(r.due_at.unwrap(), Utc::now()));
    let claim = claim_one(&mut conn, r.id, Utc::now()).unwrap();
    let input = sources::load(&mut conn, std::slice::from_ref(&claim))
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(input.title, "Title");
    assert_eq!(input.body, "Question?\n\nJourney one.");
    assert!(sources::save(&mut conn, &claim, &input, vector(), Utc::now()).unwrap());

    // An identical regenerated summary doesn't trigger another inference.
    assert!(publish(&pool, &mut conn, thread_id, "Journey one."));
    assert_eq!(
        row(&mut conn, "writing_thread_id", thread_id)
            .unwrap()
            .due_at,
        None
    );

    // A stale completion of a superseded claim is rejected and enqueues nothing.
    use crate::entities_v2::working_memory::writing_thread::persist as threads;
    conn.batch_execute(&format!(
        "UPDATE writing_threads SET generation_status='PENDING', generation_due_at=NOW() - INTERVAL '1 hour' WHERE id='{thread_id}'"
    )).unwrap();
    let mut claimed = loop {
        let c = threads::claim(&pool).unwrap().unwrap();
        if c.id == thread_id {
            break c;
        }
        threads::fail(&c, "FAILED", "not this test", &pool).unwrap();
    };
    claimed.generation_claim_id = Some(Uuid::new_v4());
    assert!(!threads::finish(&claimed, "Other", None, "Rejected.", &[], &pool).unwrap());
    assert_eq!(
        row(&mut conn, "writing_thread_id", thread_id)
            .unwrap()
            .due_at,
        None
    );

    // A member change invalidates the summary and its vector.
    conn.batch_execute(&format!(
        "UPDATE traces SET is_encrypted=true, encryption_metadata='{{}}' WHERE id='{member}'"
    ))
    .unwrap();
    assert!(row(&mut conn, "writing_thread_id", thread_id).is_none());
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Requires an explicitly configured disposable blog_test database"]
async fn one_warm_child_serves_threads_drafts_and_finalized_work() {
    let pool = pool();
    let mut conn = pool.get().unwrap();
    // Leave only this test's work due.
    conn.batch_execute("DELETE FROM atlas_embedding_sources; DELETE FROM writing_atlases;")
        .unwrap();
    let (owner, journal) = user(&mut conn);
    let (thread_id, _) = thread(&pool, &mut conn, owner, journal);
    publish(&pool, &mut conn, thread_id, "Journey.");
    let draft_id = draft(&pool, owner, journal, &text("warm ", 900));
    conn.batch_execute(&format!(
        "INSERT INTO writing_atlases(user_id, enrollment_id) VALUES('{owner}', gen_random_uuid()) ON CONFLICT (user_id) DO NOTHING"
    ))
    .unwrap();

    let dir = std::env::temp_dir().join(format!("atlas-stub-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("stub.py");
    std::fs::write(
        &script,
        "import json, sys, pathlib, hashlib, random\n\
         pathlib.Path(sys.argv[1], 'starts').open('a').write('x')\n\
         def vec(row):\n\
         \x20   r = random.Random(hashlib.sha256((row['title'] + row['content']).encode()).hexdigest())\n\
         \x20   return [r.gauss(0, 1) for _ in range(1024)]\n\
         def passages(row):\n\
         \x20   text = row.get('full_content') or row['content']\n\
         \x20   return {'vector': vec(row), 'passages': [{'start': 0, 'end': len(text), 'tokens': 3, 'vector': vec(row)}]}\n\
         for line in sys.stdin:\n\
         \x20   r = json.loads(line)\n\
         \x20   assert r['op'] in ('embed', 'embed_passages'), r['op']\n\
         \x20   f = vec if r['op'] == 'embed' else passages\n\
         \x20   print(json.dumps([f(row) for row in r['rows']]), flush=True)\n",
    )
    .unwrap();
    let opts = Options {
        budget: Duration::from_secs(60),
        python: PathBuf::from(std::env::var("PYTHON").unwrap_or_else(|_| "python3".into())),
        script,
        model_dir: dir.clone(),
        mode: Mode::Legacy,
    };
    let cfg = WorkerConfig {
        poll: Duration::from_millis(10),
        idle_unload: Duration::from_secs(60),
        call_timeout: Duration::from_secs(30),
    };
    let mut model = Model::new();
    let mut passes = 0;
    while pass(&mut conn, &opts, &cfg, &mut model).await.unwrap() {
        passes += 1;
        assert!(passes < 40);
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("starts")).unwrap(),
        "x",
        "one child"
    );
    assert!(
        row(&mut conn, "writing_thread_id", thread_id)
            .unwrap()
            .has_vector
    );
    assert!(
        row(&mut conn, "draft_trace_id", draft_id)
            .unwrap()
            .has_vector
    );

    #[derive(QueryableByName)]
    struct State {
        #[diesel(sql_type = BigInt)]
        vectors: i64,
        #[diesel(sql_type = Bool)]
        dirty: bool,
    }
    let state: State = diesel::sql_query(
        "SELECT (SELECT count(*) FROM trace_embeddings WHERE user_id = $1) AS vectors,
            (SELECT dirty FROM writing_atlases WHERE user_id = $1) AS dirty",
    )
    .bind::<diesel::sql_types::Uuid, _>(owner)
    .get_result(&mut conn)
    .unwrap();
    assert_eq!(
        state.vectors, 2,
        "finalized traces only; drafts and threads stay out"
    );
    assert!(state.dirty);

    #[derive(QueryableByName)]
    struct Passages {
        #[diesel(sql_type = BigInt)]
        passages: i64,
        #[diesel(sql_type = Text)]
        vectors: String,
    }
    let passages = |conn: &mut PgConnection| -> Passages {
        diesel::sql_query(
            "SELECT (SELECT count(*) FROM trace_passages WHERE user_id = $1) AS passages,
                (SELECT string_agg(embedding::text, ';' ORDER BY trace_id) FROM trace_embeddings WHERE user_id = $1) AS vectors",
        )
        .bind::<diesel::sql_types::Uuid, _>(owner)
        .get_result(conn)
        .unwrap()
    };
    let saved = passages(&mut conn);
    assert_eq!(
        saved.passages, 2,
        "finalized vectors are saved with their passages"
    );
    // Vectors from before passages existed are backfilled without being replaced.
    conn.batch_execute(&format!(
        "DELETE FROM trace_passages WHERE user_id = '{owner}'"
    ))
    .unwrap();
    while pass(&mut conn, &opts, &cfg, &mut model).await.unwrap() {
        passes += 1;
        assert!(passes < 60);
    }
    let backfilled = passages(&mut conn);
    assert_eq!(backfilled.passages, 2);
    assert_eq!(backfilled.vectors, saved.vectors);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
#[ignore = "Requires an explicitly configured disposable blog_test database"]
fn group_only_skips_users_still_awaiting_embeddings() {
    let pool = pool();
    let mut conn = pool.get().unwrap();
    conn.batch_execute("DELETE FROM writing_atlases;").unwrap();
    let (owner, journal) = user(&mut conn);
    NewTrace::new(
        "T".into(),
        "".into(),
        "Body.".into(),
        Utc::now().naive_utc(),
        owner,
        journal,
    )
    .create_finalized(&pool)
    .unwrap();
    conn.batch_execute(&format!(
        "UPDATE users SET ai_features_enabled = false WHERE id = '{owner}'"
    ))
    .unwrap();
    assert!(persist::next_job(&mut conn, true).unwrap().is_none());
    assert_eq!(
        persist::next_job(&mut conn, false)
            .unwrap()
            .unwrap()
            .user_id,
        owner
    );
    assert_eq!(
        persist::next_embedding_job(&mut conn)
            .unwrap()
            .unwrap()
            .user_id,
        owner,
        "finalized traces are embedded regardless of generative consent"
    );
}
