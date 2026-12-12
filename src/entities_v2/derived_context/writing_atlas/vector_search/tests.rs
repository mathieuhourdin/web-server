use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use axum::{body::to_bytes, http::StatusCode, routing::post as route, Router};
use diesel::{
    connection::SimpleConnection,
    prelude::*,
    r2d2::ConnectionManager,
    sql_types::{Array, Float4, Text, Uuid as SqlUuid},
};
use diesel_migrations::{embed_migrations, EmbeddedMigrations, MigrationHarness};
use serde_json::{json, Value};

use super::{post, DbPool, Extension, IntoResponse, Json, Session, Uuid, VectorSearchRequest};
use crate::entities_v2::derived_context::writing_atlas::model::{DIMENSIONS, MODEL_REVISION};

const MIGRATIONS: EmbeddedMigrations = embed_migrations!();

fn vector(x: f32, y: f32) -> Vec<f32> {
    let mut vector = vec![0.0; DIMENSIONS];
    vector[0] = x;
    vector[1] = y;
    vector
}

async fn search(pool: &DbPool, owner: Uuid, request: Value) -> Value {
    let mut session = Session::anonymous();
    session.set_authenticated_and_user_id(owner);
    let response = post(
        Extension(pool.clone()),
        Extension(session),
        Json(serde_json::from_value(request).unwrap()),
    )
    .await
    .unwrap()
    .into_response();
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    serde_json::from_slice(&to_bytes(response.into_body(), 32 * 1024).await.unwrap()).unwrap()
}

#[tokio::test]
#[ignore = "requires a disposable PostgreSQL with pgvector available; set ATLAS_VECTOR_SEARCH_TEST_DATABASE_URL"]
async fn pilot_vector_search_ranks_only_eligible_traces_and_falls_back() {
    let url = std::env::var("ATLAS_VECTOR_SEARCH_TEST_DATABASE_URL").unwrap();
    assert_eq!(
        url::Url::parse(&url).unwrap().path(),
        "/atlas_vector_search_test"
    );
    let pool = DbPool::builder()
        .build(ConnectionManager::<PgConnection>::new(url))
        .unwrap();
    let mut conn = pool.get().unwrap();
    conn.run_pending_migrations(MIGRATIONS).unwrap();
    let [owner, other, primary, secondary, foreign, near, distant, outsider, draft, encrypted, tail] =
        std::array::from_fn(|_| Uuid::new_v4());
    let filler = "Sans rapport. ".repeat(25);
    for user in [owner, other] {
        conn.batch_execute(&format!(
            "INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at,ai_features_enabled)
             VALUES('{user}','{user}@test.invalid','Test','Person','@{user}','unused',now(),false)"
        )).unwrap();
    }
    for (journal, author) in [(primary, owner), (secondary, owner), (foreign, other)] {
        conn.batch_execute(&format!(
            "INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
             VALUES('{journal}','{author}','Testing','','','USER_JOURNAL','ACTIVE')"
        ))
        .unwrap();
    }
    for (id, author, journal, status, date, is_encrypted, embedding) in [
        (
            tail,
            owner,
            primary,
            "FINALIZED",
            "2026-01-01",
            false,
            vector(0.0, 1.0),
        ),
        (
            near,
            owner,
            primary,
            "FINALIZED",
            "2026-01-02",
            false,
            vector(1.0, 0.1),
        ),
        (
            distant,
            owner,
            secondary,
            "FINALIZED",
            "2026-01-03",
            false,
            vector(0.0, 1.0),
        ),
        (
            outsider,
            other,
            foreign,
            "FINALIZED",
            "2026-01-04",
            false,
            vector(1.0, 0.0),
        ),
        (
            draft,
            owner,
            primary,
            "DRAFT",
            "2026-01-05",
            false,
            vector(1.0, 0.0),
        ),
        (
            encrypted,
            owner,
            primary,
            "FINALIZED",
            "2026-01-06",
            true,
            vector(1.0, 0.0),
        ),
    ] {
        let finalized = if status == "DRAFT" {
            "NULL".to_owned()
        } else {
            format!("'{date}'")
        };
        // `distant` is mostly about something else, with one passage on topic.
        let content = if id == distant {
            format!("{filler}Mémoire de test")
        } else if id == tail {
            "Sans rapport. Fin.".to_owned()
        } else {
            "Mémoire de test".to_owned()
        };
        conn.batch_execute(&format!(
            "INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,trace_type,
                 status,finalized_at,is_blank,is_encrypted,updated_at)
             VALUES('{id}','{author}','{journal}','Archive','','{content}','{date}','USER_TRACE',
                 '{status}',{finalized},false,{is_encrypted},now())"
        )).unwrap();
        diesel::sql_query(
            "INSERT INTO trace_embeddings(trace_id,user_id,source_version,model_revision,embedding)
            VALUES($1,$2,1,$3,$4)",
        )
        .bind::<SqlUuid, _>(id)
        .bind::<SqlUuid, _>(author)
        .bind::<Text, _>(MODEL_REVISION)
        .bind::<Array<Float4>, _>(embedding)
        .execute(&mut conn)
        .unwrap();
    }
    // Passages: `distant` has an off-topic opening and an on-topic passage;
    // `near` has none yet, so its whole-trace vector stands in. `tail` is on
    // topic only in a 3-token remainder, which must not count. The other
    // user's on-topic passage must never be found.
    for (trace, user, ordinal, start, end, tokens, embedding) in [
        (distant, owner, 0, 0, 350, 80, vector(0.0, 1.0)),
        (distant, owner, 1, 350, 365, 20, vector(1.0, 0.0)),
        (tail, owner, 0, 0, 14, 40, vector(0.0, 1.0)),
        (tail, owner, 1, 14, 18, 3, vector(1.0, 0.0)),
        (outsider, other, 0, 0, 15, 4, vector(1.0, 0.0)),
    ] {
        diesel::sql_query(
            "INSERT INTO trace_passages(trace_id,ordinal,user_id,char_start,char_end,token_count,embedding)
             VALUES($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind::<SqlUuid, _>(trace)
        .bind::<diesel::sql_types::SmallInt, _>(ordinal)
        .bind::<SqlUuid, _>(user)
        .bind::<diesel::sql_types::Integer, _>(start)
        .bind::<diesel::sql_types::Integer, _>(end)
        .bind::<diesel::sql_types::Integer, _>(tokens)
        .bind::<Array<Float4>, _>(embedding)
        .execute(&mut conn)
        .unwrap();
    }
    drop(conn);

    let calls = Arc::new(AtomicUsize::new(0));
    let mock_calls = calls.clone();
    let server = Router::new().route(
        "/embed",
        route(move |Json(body): Json<Value>| {
            let calls = mock_calls.clone();
            async move {
                assert_eq!(body, json!({"inputs":["memoire"],"normalize":true}));
                if calls.fetch_add(1, Ordering::Relaxed) < 2 {
                    (StatusCode::OK, Json(json!([vector(1.0, 0.0)])))
                } else {
                    (StatusCode::SERVICE_UNAVAILABLE, Json(Value::Null))
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    std::env::set_var(
        "TRACE_VECTOR_EMBEDDING_URL",
        format!("http://{}/embed", listener.local_addr().unwrap()),
    );
    std::env::set_var("TRACE_VECTOR_SEARCH_PILOT_USER_ID", owner.to_string());
    let mock = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });

    // On a fresh disposable DB without the extension, do not call the provider.
    let request = json!({"query":"memoire"});
    let response = search(&pool, owner, request.clone()).await;
    assert_eq!(response["mode"], "keyword");
    assert_eq!(response["items"].as_array().unwrap().len(), 2);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    pool.get()
        .unwrap()
        .batch_execute("CREATE EXTENSION vector")
        .unwrap();

    let response = search(&pool, owner, request.clone()).await;
    assert_eq!(response["mode"], "vector");
    let items = response["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    // Its best passage puts `distant` first. The passage is at the end, so the
    // 280-character excerpt window is moved back to end with it.
    assert_eq!(items[0]["trace_id"], json!(distant));
    let excerpt = items[0]["excerpt"].as_str().unwrap();
    assert_eq!(excerpt.chars().count(), 280);
    assert!(excerpt.ends_with("Mémoire de test"));
    assert!(items[0]["similarity"].as_f64().unwrap() > 0.999);
    assert_eq!(items[1]["trace_id"], json!(near));
    assert_eq!(items[1]["excerpt"], "Mémoire de test");
    assert!(items[1]["similarity"].as_f64().unwrap() > 0.9);
    // The on-topic remainder of `tail` is ignored; its opening ranks it.
    assert_eq!(items[2]["trace_id"], json!(tail));
    assert!(items[2]["similarity"].as_f64().unwrap() < 0.1);

    let response = search(
        &pool,
        owner,
        json!({
            "query":"memoire", "journal_ids":[primary, foreign],
            "from":"2026-01-02T00:00:00Z", "to":"2026-01-03T00:00:00Z"
        }),
    )
    .await;
    assert_eq!(response["items"].as_array().unwrap().len(), 1);
    assert_eq!(response["items"][0]["trace_id"], json!(near));
    let response = search(
        &pool,
        owner,
        json!({"query":"memoire", "journal_ids":[foreign]}),
    )
    .await;
    assert_eq!(response["items"], json!([]));
    assert_eq!(calls.load(Ordering::Relaxed), 2);

    let mut stranger = Session::anonymous();
    stranger.set_authenticated_and_user_id(other);
    let denied = post(
        Extension(pool.clone()),
        Extension(stranger),
        Json(serde_json::from_value::<VectorSearchRequest>(request.clone()).unwrap()),
    )
    .await;
    assert_eq!(denied.err().unwrap().status_code, 404);
    assert_eq!(calls.load(Ordering::Relaxed), 2);

    let response = search(&pool, owner, request).await;
    assert_eq!(response["mode"], "keyword");
    assert_eq!(response["items"].as_array().unwrap().len(), 2);
    assert!(response["items"][0].get("similarity").is_none());
    assert_eq!(calls.load(Ordering::Relaxed), 3);

    mock.abort();
    std::env::remove_var("TRACE_VECTOR_EMBEDDING_URL");
    std::env::remove_var("TRACE_VECTOR_SEARCH_PILOT_USER_ID");
}
