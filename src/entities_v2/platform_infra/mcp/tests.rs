use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use axum::{extract::Form, http::HeaderMap, routing::post, Extension, Json, Router};
use diesel::{
    connection::SimpleConnection,
    prelude::*,
    r2d2::ConnectionManager,
    sql_types::{Text, Uuid as SqlUuid},
};
use diesel_migrations::{embed_migrations, EmbeddedMigrations, MigrationHarness};
use serde_json::{json, Value};

use super::*;

const MIGRATIONS: EmbeddedMigrations = embed_migrations!();

#[derive(QueryableByName)]
struct Identifier {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
}

async fn spawn(app: Router, listener: tokio::net::TcpListener) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() })
}

async fn rpc(
    client: &reqwest::Client,
    resource: &str,
    token: &str,
    method: &str,
    params: Value,
) -> reqwest::Response {
    client
        .post(resource)
        .bearer_auth(token)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-11-25")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
        .send()
        .await
        .unwrap()
}

async fn call(client: &reqwest::Client, resource: &str, name: &str, arguments: Value) -> Value {
    let response = rpc(
        client,
        resource,
        "valid",
        "tools/call",
        json!({"name":name,"arguments":arguments}),
    )
    .await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    let result: Value = response.json().await.unwrap();
    assert!(result["error"].is_null(), "{name}: {result}");
    result["result"].clone()
}

#[tokio::test]
#[ignore = "requires a disposable PostgreSQL database and pgvector; set HUPO_MCP_TEST_DATABASE_URL"]
async fn oauth_transport_and_read_tools_are_scoped_to_the_pilot() {
    let db_url = std::env::var("HUPO_MCP_TEST_DATABASE_URL").unwrap();
    assert_eq!(url::Url::parse(&db_url).unwrap().path(), "/hupo_mcp_test");
    let pool = DbPool::builder()
        .build(ConnectionManager::<PgConnection>::new(db_url))
        .unwrap();
    let mut conn = pool.get().unwrap();
    conn.run_pending_migrations(MIGRATIONS).unwrap();
    conn.batch_execute("CREATE EXTENSION IF NOT EXISTS vector")
        .unwrap();

    let [owner, other, journal, foreign, locked, trace, second, outsider, draft, private, episode, reply] =
        std::array::from_fn(|_| Uuid::new_v4());
    let [stale, locked_draft, foreign_draft] = std::array::from_fn(|_| Uuid::new_v4());
    let snapshot = "2026-12-11T12:00:00Z";
    conn.batch_execute(&format!(
        "INSERT INTO users(id,email,first_name,last_name,handle,password,updated_at,ai_features_enabled)
         VALUES ('{owner}','{owner}@test.invalid','Local','Pilot','@{owner}','unused',now(),false),
                ('{other}','{other}@test.invalid','Other','User','@{other}','unused',now(),false);
         INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status)
         VALUES ('{journal}','{owner}','Ideas','','','USER_JOURNAL','ACTIVE'),
                ('{foreign}','{other}','Foreign','','','USER_JOURNAL','ACTIVE');
         INSERT INTO journals(id,user_id,title,subtitle,content,journal_type,status,is_encrypted)
         VALUES ('{locked}','{owner}','Locked','','','USER_JOURNAL','ACTIVE',true);
         INSERT INTO traces(id,user_id,journal_id,title,subtitle,content,interaction_date,trace_type,
            status,finalized_at,is_blank,is_encrypted,continues_trace_id,updated_at)
         VALUES ('{trace}','{owner}','{journal}','First','','Notes on mémoire','2026-12-01',
            'USER_TRACE','FINALIZED','2026-12-01',false,false,NULL,now()),
           ('{second}','{owner}','{journal}','Second','','More notes','2026-12-02',
            'USER_TRACE','FINALIZED','2026-12-02',false,false,'{trace}',now()),
           ('{outsider}','{other}','{foreign}','Other','','Private notes','2026-12-01',
            'USER_TRACE','FINALIZED','2026-12-01',false,false,NULL,now()),
           ('{draft}','{owner}','{journal}','Draft','','Draft notes, première idée','2026-12-01',
            'USER_TRACE','DRAFT',NULL,false,false,NULL,now()),
           ('{stale}','{owner}','{journal}','Stale','','Old draft notes','2026-11-01',
            'BIO_TRACE','DRAFT',NULL,false,false,NULL,now()),
           ('{locked_draft}','{owner}','{locked}','Locked','','Locked draft notes','2026-12-01',
            'USER_TRACE','DRAFT',NULL,false,false,NULL,now()),
           ('{foreign_draft}','{other}','{foreign}','Foreign','','Foreign draft notes','2026-12-01',
            'USER_TRACE','DRAFT',NULL,false,false,NULL,now()),
           ('{private}','{owner}','{journal}','Encrypted','','Encrypted notes','2026-12-01',
            'USER_TRACE','FINALIZED','2026-12-01',false,true,NULL,now());
         UPDATE journals SET current_draft_id=CASE id WHEN '{journal}' THEN '{draft}'::uuid
             WHEN '{locked}' THEN '{locked_draft}'::uuid ELSE '{foreign_draft}'::uuid END
         WHERE id IN ('{journal}','{locked}','{foreign}');
         -- The pilot's reply on someone else's trace: in the Atlas, out of MCP scope.
         INSERT INTO traces(id,user_id,journal_id,parent_trace_id,complement_audience_mode,title,subtitle,
            content,interaction_date,trace_type,status,finalized_at,is_blank,is_encrypted,updated_at)
         VALUES ('{reply}','{owner}',NULL,'{outsider}','PARENT','Reply','','Reply notes','2026-12-01',
            'TRACE_COMPLEMENT','FINALIZED','2026-12-01',false,false,now());
         INSERT INTO trace_embeddings(trace_id,user_id,source_version,model_revision,embedding)
         SELECT id,user_id,1,'{model}',ARRAY[1::real]||array_fill(0::real,ARRAY[1023])
         FROM traces WHERE id IN ('{trace}','{second}','{outsider}');
         INSERT INTO atlas_episodes(id,user_id,params_version,started_on,ended_on,sealed,
               trace_ids,members,representatives,terms,title,centroid,display_rank)
         VALUES ('{episode}','{owner}','test','2026-12-01','2026-12-02',false,
             ARRAY['{trace}'::uuid,'{second}'::uuid],'[]','[]','{{}}','Test episode',
             ARRAY[1::real]||array_fill(0::real,ARRAY[1023]),0);",
        model = crate::entities_v2::derived_context::writing_atlas::EMBEDDING_MODEL_REVISION,
    )).unwrap();
    let thread = diesel::sql_query("SELECT id FROM writing_threads WHERE user_id = $1")
        .bind::<SqlUuid, _>(owner)
        .get_result::<Identifier>(&mut conn)
        .unwrap()
        .id;
    diesel::sql_query("UPDATE writing_atlases SET generated_at=$2::text::timestamptz,snapshot=$3 WHERE user_id=$1")
        .bind::<SqlUuid, _>(owner)
        .bind::<Text, _>(snapshot)
        .bind::<diesel::sql_types::Jsonb, _>(json!({
            "included_trace_count": 3, "ungrouped_trace_ids":[],
            "groups": [{"id":"g_01","fallback_title":"Local theme","trace_ids":[trace,second]},
                       {"id":"g_02","fallback_title":"Reply theme","trace_ids":[reply]}],
            "domains": [{"id":"d_01","trace_ids":[trace,second]},{"id":"d_02","trace_ids":[reply]}],
            "centroids": {"private_fixture":"never exposed"}
        }))
        .execute(&mut conn).unwrap();
    drop(conn);

    let api_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = format!("http://{}", api_listener.local_addr().unwrap());
    let resource = format!("{api}/mcp");
    let issuer_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", issuer_listener.local_addr().unwrap());
    let revoked = Arc::new(AtomicBool::new(false));
    let fake_issuer = issuer.clone();
    let fake_resource = resource.clone();
    let fake_revoked = revoked.clone();
    let mock = Router::new().route("/introspect", post(move |headers: HeaderMap, Form(form): Form<TokenForm>| {
        let issuer = fake_issuer.clone();
        let resource = fake_resource.clone();
        let revoked = fake_revoked.clone();
        async move {
            assert_eq!(headers["authorization"], "Basic aHVwby1hcGk6c3ludGhldGlj");
            let token = form.token.as_str();
            if token == "valid" && revoked.load(Ordering::Relaxed) {
                return Json(json!({"active":false}));
            }
            Json(json!({
                "active":true, "iss":issuer, "sub":if token == "foreign" { "someone-else" } else { "pilot" },
                "client_id":if token == "bad-client" { "another-app" } else { "pilot-client" },
                "aud":if token == "bad-audience" { format!("{resource}/other") } else { resource },
                "scope":if token == "missing-scope" { "openid" } else { "openid hupo:read" },
                "exp":Utc::now().timestamp() + if token == "expired" { -60 } else { 60 },
                "token_type":"Bearer", "typ":if token == "refresh" { "Refresh" } else { "Bearer" }
            }))
        }
    }));
    let mock = spawn(mock, issuer_listener).await;
    let owner_id = owner.to_string();
    let introspection_url = format!("{issuer}/introspect");
    let settings = [
        ("HUPO_MCP_URL", resource.as_str()),
        ("HUPO_MCP_OWNER_ID", owner_id.as_str()),
        ("HUPO_MCP_OAUTH_ISSUER", issuer.as_str()),
        (
            "HUPO_MCP_OAUTH_INTROSPECTION_URL",
            introspection_url.as_str(),
        ),
        ("HUPO_MCP_INTROSPECTION_CLIENT_ID", "hupo-api"),
        ("HUPO_MCP_INTROSPECTION_SECRET", "synthetic"),
        ("HUPO_MCP_OAUTH_CLIENT_ID", "pilot-client"),
        ("HUPO_MCP_OAUTH_SUBJECT", "pilot"),
    ];
    for (name, value) in settings {
        std::env::set_var(name, value);
    }
    let app = crate::router::create_router().layer(Extension(pool.clone()));
    let hupo = spawn(app, api_listener).await;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(4))
        .build()
        .unwrap();
    let response = client.get(&resource).send().await.unwrap();
    assert_eq!(response.status(), 401);
    assert!(response.headers()["www-authenticate"]
        .to_str()
        .unwrap()
        .contains(auth::METADATA_PATH));
    let response = client
        .get(format!("{api}{}", auth::METADATA_PATH))
        .send()
        .await
        .unwrap();
    let metadata: Value = response.json().await.unwrap();
    assert_eq!(metadata["resource"], resource);
    assert_eq!(metadata["authorization_servers"][0], issuer);

    for (token, status) in [
        ("bad-audience", 401),
        ("bad-client", 401),
        ("foreign", 401),
        ("expired", 401),
        ("refresh", 401),
        ("missing-scope", 403),
    ] {
        assert_eq!(
            rpc(&client, &resource, token, "tools/list", json!({}))
                .await
                .status(),
            status,
            "{token}"
        );
    }
    let init = rpc(&client,&resource,"valid","initialize",json!({
        "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"hupo-test","version":"1"}
    })).await;
    assert_eq!(init.status(), 200);
    let init: Value = init.json().await.unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "Hupo");
    let tools: Value = rpc(&client, &resource, "valid", "tools/list", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), TOOLS.len());
    assert!(tools
        .iter()
        .all(|tool| tool["annotations"]["readOnlyHint"] == true));
    assert_eq!(
        tools[0]["_meta"]["securitySchemes"][0]["scopes"][0],
        "hupo:read"
    );

    for (name, args, expected) in [
        ("list_journals", json!({}), json!(1)),
        ("get_trace", json!({"trace_id":trace}), json!(trace)),
        ("list_drafts", json!({}), json!(1)),
        ("list_drafts", json!({"query":"premiere idee"}), json!(1)),
        ("list_drafts", json!({"query":"premi"}), json!(1)),
        ("list_drafts", json!({"query":"notes absentes"}), json!(0)),
        ("get_draft", json!({"trace_id":draft}), json!(draft)),
        ("get_related_traces", json!({"trace_id":trace}), json!(1)),
        ("list_threads", json!({}), json!(1)),
        ("get_thread", json!({"thread_id":thread}), json!(2)),
        (
            "get_related_thread_traces",
            json!({"thread_id":thread}),
            json!(0),
        ),
        ("list_themes", json!({"kind":"domain"}), json!(1)),
        ("list_themes", json!({"kind":"group"}), json!(1)),
        (
            "get_theme",
            json!({"kind":"group","id":"g_01","generated_at":snapshot}),
            json!(2),
        ),
        ("list_episodes", json!({}), json!(1)),
        ("get_episode", json!({"episode_id":episode}), json!(2)),
    ] {
        let result = call(&client, &resource, name, args).await;
        assert_eq!(result["isError"], false, "{name}: {result}");
        let data = &result["structuredContent"];
        let actual = if name == "get_trace" || name == "get_draft" {
            data["trace_id"].clone()
        } else if name.starts_with("list_") || name.starts_with("get_related_") {
            json!(data["items"].as_array().unwrap().len())
        } else {
            json!(data["traces"]["items"].as_array().unwrap().len())
        };
        assert_eq!(actual, expected, "{name}");
    }
    let result = call(
        &client,
        &resource,
        "get_theme",
        json!({"kind":"group","id":"g_02","generated_at":snapshot}),
    )
    .await;
    assert_eq!(
        result["isError"], true,
        "a theme with an out-of-scope trace"
    );
    for id in [outsider, draft, private, reply] {
        let result = call(&client, &resource, "get_trace", json!({"trace_id":id})).await;
        assert_eq!(result["isError"], true);
        assert!(result["structuredContent"].is_null());
    }
    for id in [trace, stale, locked_draft, foreign_draft] {
        let result = call(&client, &resource, "get_draft", json!({"trace_id":id})).await;
        assert_eq!(result["isError"], true, "get_draft {id}");
        assert!(result["structuredContent"].is_null());
    }
    let draft_read = call(&client, &resource, "get_draft", json!({"trace_id":draft})).await;
    let draft_read = &draft_read["structuredContent"];
    assert_eq!(draft_read["status"], "draft");
    assert_eq!(draft_read["text"], "Draft notes, première idée");
    assert_eq!(draft_read["next_offset"], Value::Null);
    assert!(draft_read["url"]
        .as_str()
        .unwrap()
        .ends_with(&draft.to_string()));
    let result = call(&client, &resource, "list_drafts", json!({"query":"  "})).await;
    assert_eq!(result["isError"], true, "blank draft query");
    let result = call(
        &client,
        &resource,
        "search_traces",
        json!({"query":"memoire"}),
    )
    .await;
    assert_eq!(result["structuredContent"]["mode"], "keyword");
    assert_eq!(
        result["structuredContent"]["items"][0]["trace_id"],
        json!(trace)
    );
    revoked.store(true, Ordering::Relaxed);
    assert_eq!(
        rpc(&client, &resource, "valid", "tools/list", json!({}))
            .await
            .status(),
        401
    );

    hupo.abort();
    mock.abort();
    for (name, _) in settings {
        std::env::remove_var(name);
    }
}

#[derive(serde::Deserialize)]
struct TokenForm {
    token: String,
}

#[tokio::test]
#[ignore = "run through ops/mcp/smoke.py with a disposable Keycloak realm"]
async fn keycloak_oauth_token_can_initialize_mcp() {
    let resource = std::env::var("HUPO_MCP_URL").unwrap();
    let token = std::env::var("HUPO_MCP_SMOKE_TOKEN").unwrap();
    let revoked = std::env::var("HUPO_MCP_SMOKE_REVOKED_TOKEN").unwrap();
    let url = url::Url::parse(&resource).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", url.port().unwrap()))
        .await
        .unwrap();
    let server = spawn(crate::router::create_router(), listener).await;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    let init = rpc(&client, &resource, &token, "initialize", json!({
        "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"keycloak-smoke","version":"1"}
    })).await;
    assert_eq!(init.status(), 200);
    assert_eq!(
        init.json::<Value>().await.unwrap()["result"]["serverInfo"]["name"],
        "Hupo"
    );
    assert_eq!(
        rpc(&client, &resource, &revoked, "tools/list", json!({}))
            .await
            .status(),
        401
    );
    server.abort();
}
