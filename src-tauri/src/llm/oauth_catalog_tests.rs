use super::accounts::refresh_provider_models_inner;
use super::providers::xai_oauth::StoredOAuthTokens;
use super::repo::{self as llm_repo, ProviderAccount, ProviderAccountConfig};
use super::{BillingLane, ProviderType};
use crate::commands::list_provider_views;
use crate::state::{AppPaths, AppState};
use crate::storage::{self, repo};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

#[tokio::test]
async fn oauth_catalog_uses_the_session_and_keeps_the_last_good_list() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::under(dir.path().into());
    let (db, _) = storage::open(&paths.db_path, &paths.backup_dir).unwrap();
    let pid = repo::ensure_default_profile(&db, "/tmp/p").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let account = ProviderAccount {
        id: "work".into(),
        provider_type: ProviderType::XaiOAuth,
        label: "Work Grok".into(),
        keychain_ref: Some("provider:work".into()),
        billing_lane: BillingLane::Subscription,
        status: "connected".into(),
        last_verified_at: None,
        last_error: None,
        config: ProviderAccountConfig {
            custom_models: vec!["mine".into()],
            endpoint_override: Some(format!("{base}/v1/")),
            ..Default::default()
        },
    };
    llm_repo::upsert_provider_account(&db, &account).unwrap();
    let state = AppState::new(paths, db, pid);
    let tokens = StoredOAuthTokens {
        access_token: "expired".into(),
        refresh_token: Some("refresh".into()),
        expires_at_epoch: 0,
        token_endpoint: format!("{base}/token"),
        endpoint_base: format!("{base}/ignored"),
        scope: None,
    };
    state
        .secrets
        .store("provider:work", &serde_json::to_string(&tokens).unwrap())
        .unwrap();
    let server = tokio::spawn(async move {
        for (status, body) in [
            ("200 OK", r#"{"access_token":"fresh","expires_in":3600}"#),
            (
                "200 OK",
                r#"{"data":[{"id":" grok-new "},{"id":"grok-new"},{"id":" "}]}"#,
            ),
            ("200 OK", r#"{"data":[]}"#),
            ("503 Unavailable", "unavailable"),
        ] {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = BufReader::new(stream);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(socket.read_line(&mut headers).await.unwrap(), 0);
            }
            if headers.starts_with("POST /token ") {
                assert!(body.contains("access_token"));
            } else {
                assert!(headers.starts_with("GET /v1/models "));
                assert!(headers.to_lowercase().contains("authorization: bearer fresh\r\n"));
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let before = list_provider_views(&state).unwrap().remove(0);
    assert!(before.models.iter().any(|m| m.id == "grok-4.6"));
    let live = refresh_provider_models_inner(&state, "work").await.unwrap();
    assert!(live.iter().any(|m| m.id == "grok-new"));
    assert!(live.iter().any(|m| m.id == "mine" && m.custom));
    assert!(live.iter().any(|m| m.id == "grok-4.6"));
    for _ in 0..2 {
        assert!(refresh_provider_models_inner(&state, "work").await.is_err());
        assert_eq!(list_provider_views(&state).unwrap()[0].models, live);
    }
    server.await.unwrap();
}
