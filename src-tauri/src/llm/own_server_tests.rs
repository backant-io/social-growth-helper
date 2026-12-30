use super::accounts::{connect_openai_compatible, refresh_provider_models_inner};
use super::fallback::{choices, ModelFix};
use super::providers::{mock::MockLlmProvider, openai_compat::OpenAiCompatProvider};
use super::repo::{self, is_on_own_network, ProviderAccount, ProviderAccountConfig, TaskModelRoutePatch};
use super::router::{LlmRouter, RouteOverride};
use super::*;
use crate::commands::{list_provider_views, ProviderAccountView};
use crate::secrets::{MemoryBackend, Platform, SecretsService};
use crate::state::{AppPaths, AppState};
use crate::storage;
use rusqlite::Connection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

const HOME: &str = "http://192.168.1.20:8080/v1";
const PUBLIC: &str = "https://models.example/v1";
const LIST: &str = r#"{"object":"list","data":[{"id":"qwen4"}]}"#;
const NO_LIST: &str = r#"{"object":"list","data":[]}"#;
const QUESTION_IS_EMPTY: &str = r#"{"error":{"message":"messages is required"}}"#;
const NO_KEY: &str = r#"{"error":{"message":"Incorrect API key provided"}}"#;
const ANSWER: &str = r#"{"choices":[{"message":{"content":"from my server"}}]}"#;
const SEES_ALL: ProviderCapabilities = ProviderCapabilities { vision: true, json_schema: true, streaming: true, thinking: true };

type Asked = Arc<Mutex<Vec<serde_json::Value>>>;

async fn server(answer: impl Fn(&str, &serde_json::Value) -> (u16, String) + Send + 'static) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let asked: Asked = Arc::default();
    let seen = asked.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut socket = BufReader::new(stream);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                assert_ne!(socket.read_line(&mut head).await.unwrap(), 0);
            }
            let length = head.to_lowercase().split("content-length: ").nth(1).and_then(|rest| rest.lines().next()?.parse().ok()).unwrap_or(0);
            let mut body = vec![0; length];
            socket.read_exact(&mut body).await.unwrap();
            let question = serde_json::from_slice(&body).unwrap_or_default();
            let path = head.split(' ').nth(1).unwrap().to_string();
            let (status, text) = answer(&path, &question);
            if question["messages"].is_array() {
                seen.lock().unwrap().push(question);
            }
            let response = format!("HTTP/1.1 {status} x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (base, asked)
}

async fn answers(list: (u16, &'static str), chat: (u16, &'static str)) -> String {
    server(move |path, _| if path == "/v1/models" { (list.0, list.1.into()) } else { (chat.0, chat.1.into()) }).await.0
}

async fn nobody_listens() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    format!("http://{}/v1", listener.local_addr().unwrap())
}

fn app() -> (tempfile::TempDir, AppState) {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::under(dir.path().into());
    let (db, _) = storage::open(&paths.db_path, &paths.backup_dir).unwrap();
    let profile = storage::repo::ensure_default_profile(&db, "/tmp/p").unwrap();
    let mut state = AppState::new(paths, db, profile);
    state.secrets = no_secrets();
    (dir, state)
}

async fn connect(state: &AppState, address: &str, typed: &[&str]) -> ProviderAccountView {
    let typed = typed.iter().map(ToString::to_string).collect();
    connect_openai_compatible(state, None, address.into(), None, Some(typed)).await.unwrap()
}

#[tokio::test]
async fn a_server_that_cannot_work_is_never_connected_and_says_why() {
    let page = "<html>a different program</html>";
    for (list, chat, typed, status, reason) in [
        ((404, "no"), (404, "no"), vec!["qwen4"], "disconnected", "There is no OpenAI-compatible API at"),
        ((200, page), (200, page), vec![], "disconnected", "Correct the address"),
        ((200, r#"{"error":"Unexpected endpoint"}"#), (200, "{}"), vec![], "disconnected", "It usually ends with /v1."),
        ((200, r#"{"error":"Unexpected endpoint"}"#), (200, "{}"), vec!["qwen4"], "disconnected", "It usually ends with /v1."),
        ((200, page), (400, QUESTION_IS_EMPTY), vec!["qwen4"], "disconnected", "Correct the address"),
        ((200, "{}"), (404, r#"{"detail":"Not Found"}"#), vec!["qwen4"], "disconnected", "Correct the address"),
        ((404, "no"), (404, "<html>our car models</html>"), vec!["qwen4"], "disconnected", "Correct the address"),
        ((200, r#"{"models":[{"name":"qwen4"}]}"#), (400, QUESTION_IS_EMPTY), vec![], "disconnected", "type the model IDs"),
        ((200, NO_LIST), (400, QUESTION_IS_EMPTY), vec![], "disconnected", "shows no models"),
        ((404, "no"), (400, QUESTION_IS_EMPTY), vec![], "disconnected", "type the model IDs"),
        ((401, NO_KEY), (401, NO_KEY), vec![], "expired", "did not accept the API key"),
        ((200, LIST), (401, NO_KEY), vec![], "expired", "did not accept the API key"),
        ((503, "starting"), (503, "starting"), vec![], "error", "returned HTTP 503"),
    ] {
        let (_dir, state) = app();
        let view = connect(&state, &answers(list, chat).await, &typed).await;
        assert_eq!(view.status, status, "{list:?} {chat:?}");
        let shown = view.last_error.unwrap();
        assert!(shown.contains(reason), "{list:?} {chat:?}: {shown}");
    }
    let (_dir, state) = app();
    let view = connect(&state, &nobody_listens().await, &["qwen4"]).await;
    assert_eq!(view.status, "offline");
    assert!(view.last_error.unwrap().contains("No server answers at"));
}

#[tokio::test]
async fn an_address_that_is_not_complete_is_refused_before_it_is_stored() {
    let (_dir, state) = app();
    for address in ["127.0.0.1:8080/v1", "http://", "ftp://127.0.0.1/v1"] {
        assert!(connect_openai_compatible(&state, None, address.into(), None, None).await.is_err(), "{address}");
    }
    assert!(list_provider_views(&state).unwrap().is_empty());
}

#[tokio::test]
async fn a_server_without_a_model_list_works_with_the_models_that_the_user_typed() {
    let (_dir, state) = app();
    let view = connect(&state, &answers((404, "no"), (400, QUESTION_IS_EMPTY)).await, &["my-model"]).await;
    assert_eq!((view.status.as_str(), view.models[0].id.as_str(), view.last_error), ("connected", "my-model", None));
}

#[tokio::test]
async fn a_model_list_in_a_different_form_does_not_stop_a_server_that_works() {
    let no_model = r#"{"error":{"message":"model '' not found"}}"#;
    for (list, chat) in [
        ((200, r#"[{"id":"qwen4"}]"#), (400, QUESTION_IS_EMPTY)),
        ((200, r#"{"models":[{"name":"qwen4"}]}"#), (400, QUESTION_IS_EMPTY)),
        ((200, "{}"), (400, QUESTION_IS_EMPTY)),
        ((404, "no"), (404, no_model)),
    ] {
        let (_dir, state) = app();
        let view = connect(&state, &answers(list, chat).await, &["my-model"]).await;
        assert_eq!((view.status.as_str(), view.last_error), ("connected", None), "{list:?} {chat:?}");
    }
    let (_dir, state) = app();
    let bare = r#"[{"id":"qwen4"},{"id":"qwen4-vl"}]"#;
    assert_eq!(connect(&state, &answers((200, bare), (400, QUESTION_IS_EMPTY)).await, &[]).await.status, "connected");
    let models = refresh_provider_models_inner(&state, "openai_compatible").await.unwrap();
    assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["qwen4", "qwen4-vl"]);
}

#[tokio::test]
async fn the_models_of_the_server_are_known_after_a_restart_and_change_with_the_address() {
    let (_dir, state) = app();
    let list = r#"{"data":[{"id":"text-one","architecture":{"input_modalities":["text"]}},{"id":"text-two","capabilities":{"vision":false}},{"id":"qwen4-vl","architecture":{"input_modalities":["text","image"]}},{"id":"qwen4"}]}"#;
    connect(&state, &answers((200, list), (400, QUESTION_IS_EMPTY)).await, &["qwen4"]).await;
    refresh_provider_models_inner(&state, "openai_compatible").await.unwrap();
    state.remote_models.lock().unwrap().clear();
    let models = list_provider_views(&state).unwrap().remove(0).models;
    let known: Vec<(&str, bool)> = models.iter().map(|m| (m.id.as_str(), m.capabilities.vision)).collect();
    assert_eq!(known, [("qwen4", true), ("text-one", false), ("text-two", false), ("qwen4-vl", true)], "the model that the user typed comes first");

    let moved = connect(&state, &answers((200, NO_LIST), (400, QUESTION_IS_EMPTY)).await, &[]).await;
    assert_eq!(moved.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["qwen4"], "the list of the old server is gone");
    let refreshed = refresh_provider_models_inner(&state, "openai_compatible").await.unwrap_err().to_string();
    assert!(refreshed.contains("shows no models"), "{refreshed}");
}

fn no_secrets() -> Arc<SecretsService> {
    Arc::new(SecretsService::with_backend(Box::new(MemoryBackend::new()), Platform::Macos, true))
}

fn question(task: TaskType) -> LlmRequest {
    LlmRequest { task_type: task, model_id: "qwen4".into(), system_prompt: None, messages: vec![LlmMessage::user_text("hi")], temperature: None, reasoning_effort: None, max_tokens: None, json_schema: None, prompt_version: None }
}

fn question_with_picture(task: TaskType) -> LlmRequest {
    let mut req = question(task);
    req.messages[0].parts.push(LlmContentPart::AboutTheImages { text: "The picture shows a chart.".into() });
    req.messages[0].parts.push(LlmContentPart::ImageBase64 { media_type: "image/png".into(), data_base64: "AA==".into() });
    req
}

#[tokio::test]
async fn each_failure_of_the_server_has_the_kind_that_the_fallback_knows() {
    for (status, body, kind) in [
        (401, "no", LlmErrorKind::AuthExpired),
        (403, "<html>", LlmErrorKind::AuthExpired),
        (429, "slow down", LlmErrorKind::RateLimited),
        (402, "pay", LlmErrorKind::RateLimited),
        (400, "Your credit balance is too low", LlmErrorKind::RateLimited),
        (400, "the prompt is too long", LlmErrorKind::RequestRejected),
        (404, r#"{"error":"model not found"}"#, LlmErrorKind::ProviderDown),
        (502, "<html>bad gateway</html>", LlmErrorKind::ProviderDown),
        (500, "image input is not supported - hint: provide the mmproj", LlmErrorKind::UnsupportedCapability),
        (400, "qwen4 is not a multimodal model", LlmErrorKind::UnsupportedCapability),
        (200, "<html>", LlmErrorKind::ProviderDown),
        (200, r#"{"choices":[{"message":{"content":""}}]}"#, LlmErrorKind::ProviderDown),
    ] {
        let base = answers((200, LIST), (status, body)).await;
        let provider = OpenAiCompatProvider::new("own", base, None, no_secrets());
        let error = provider.complete(&question(TaskType::PostScoring)).await.unwrap_err();
        assert_eq!(error.kind, kind, "{status} {body}: {}", error.message);
        assert!(error.is_retryable_with_fallback());
    }
    let provider = OpenAiCompatProvider::new("own", nobody_listens().await, None, no_secrets());
    let error = provider.complete(&question(TaskType::PostScoring)).await.unwrap_err();
    assert_eq!(error.kind, LlmErrorKind::Offline);
}

#[tokio::test]
async fn the_log_never_shows_the_text_that_a_server_repeats_in_its_refusal() {
    let post = "PRIVATE WORDS of the user ".repeat(20);
    let vllm = format!("1 validation error: [{{'type': 'text', 'text': '{post}'}}]");
    for body in [
        serde_json::json!({ "detail": [{ "type": "missing", "input": [{ "text": post, "type": "text" }] }] }),
        serde_json::json!({ "detail": [{ "type": "list_type", "input": post }] }),
        serde_json::json!({ "object": "error", "message": vllm }),
        serde_json::json!({ "error": format!("no template for: {post}") }),
    ]
    .map(|body| body.to_string())
    .into_iter()
    .chain([format!("Invalid value\n{post}")])
    {
        let (base, _) = server(move |_, _| (400, body.clone())).await;
        let error = OpenAiCompatProvider::new("own", base, None, no_secrets()).complete(&question(TaskType::PostScoring)).await.unwrap_err();
        assert!(error.message.contains("PRIVATE"), "the user can read the answer of the server: {}", error.message);
        let line = crate::logging::redact(&format!("WARN Post Scoring failed: {}", error.message));
        assert!(!line.contains("PRIVATE") && line.contains("returned HTTP 400"), "{line}");
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    db: Mutex<Connection>,
    router: LlmRouter,
}

impl Rig {
    fn new(own_server: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (conn, _) = storage::open(&dir.path().join("a.db"), &dir.path().join("b")).unwrap();
        let rig = Self { _dir: dir, db: Mutex::new(conn), router: LlmRouter::new() };
        rig.add("own", ProviderType::OpenAiCompatible, ProviderAccountConfig { endpoint_override: Some(own_server.into()), server_models: vec!["qwen4".into()], ..Default::default() });
        rig.router.register_provider(Arc::new(OpenAiCompatProvider::new("own", own_server, None, no_secrets())));
        rig
    }

    fn add(&self, id: &str, pt: ProviderType, config: ProviderAccountConfig) {
        let account = ProviderAccount { id: id.into(), provider_type: pt, label: format!("{id} label"), keychain_ref: None, billing_lane: pt.billing_lane(), status: "connected".into(), last_verified_at: None, last_error: None, config };
        repo::upsert_provider_account(&self.db.lock().unwrap(), &account).unwrap();
    }

    fn mock(&self, id: &str, pt: ProviderType) -> Arc<MockLlmProvider> {
        if id != "own" {
            self.add(id, pt, ProviderAccountConfig::default());
        }
        let mock = Arc::new(MockLlmProvider::new(id, pt, SEES_ALL));
        self.router.register_provider(mock.clone());
        mock
    }

    fn route(&self, task: TaskType, (account, model): (&str, &str), fallback: Option<(&str, &str)>) {
        let patch = TaskModelRoutePatch {
            task_type: task,
            provider_account_id: Some(account.into()),
            model_id: Some(model.into()),
            reasoning_effort: None,
            temperature: None,
            fallback_account_id: fallback.map(|f| f.0.into()),
            fallback_model_id: fallback.map(|f| f.1.into()),
            max_calls_per_hour: None,
        };
        repo::save_task_route(&self.db.lock().unwrap(), patch).unwrap();
    }

    fn accounts_in_order(&self, task: TaskType) -> Vec<String> {
        let conn = self.db.lock().unwrap();
        let route = repo::get_task_route(&conn, task).unwrap();
        choices(&route, &repo::list_provider_accounts(&conn).unwrap(), None).into_iter().map(|choice| choice.account_id).collect()
    }
}

#[tokio::test]
async fn claude_answers_when_the_own_server_is_down() {
    let rig = Rig::new(&nobody_listens().await);
    let claude = rig.mock("claude", ProviderType::ClaudeCli);
    let paid = rig.mock("paid", ProviderType::AnthropicApi);
    rig.route(TaskType::ReplyDrafting, ("own", "qwen4"), None);
    let res = rig.router.complete(&rig.db, question(TaskType::ReplyDrafting), None).await.unwrap();
    assert_eq!((res.provider_account_id.as_str(), res.used_fallback), ("claude", true));
    assert!(res.fallback_reason.unwrap().contains("No server answers at"));
    assert_eq!((claude.recorded_calls().len(), paid.recorded_calls().len()), (1, 0));

    claude.push_err(LlmError::new(LlmErrorKind::RateLimited, "limit"));
    claude.push_err(LlmError::new(LlmErrorKind::RateLimited, "limit"));
    let error = rig.router.complete(&rig.db, question(TaskType::ReplyDrafting), None).await.unwrap_err();
    assert_eq!((error.kind, paid.recorded_calls().len()), (LlmErrorKind::Offline, 0), "a free server never changes to an account that costs money");
    let problem = rig.router.problem(&rig.db.lock().unwrap(), TaskType::ReplyDrafting).unwrap().unwrap();
    assert_eq!((problem.message.as_str(), problem.fix), ("own label cannot be reached from this computer.", ModelFix::TryAgain));
}

#[tokio::test]
async fn the_own_server_answers_when_claude_is_at_its_limit() {
    let (base, asked) = server(|_, _| (200, ANSWER.into())).await;
    let rig = Rig::new(&base);
    let claude = rig.mock("claude", ProviderType::ClaudeCli);
    rig.route(TaskType::ReplyDrafting, ("claude", "sonnet"), None);
    for _ in 0..2 {
        claude.push_err(LlmError::new(LlmErrorKind::RateLimited, "Claude usage limit reached"));
    }
    let res = rig.router.complete(&rig.db, question(TaskType::ReplyDrafting), None).await.unwrap();
    assert_eq!((res.text.as_str(), res.model_id.as_str(), res.used_fallback), ("from my server", "qwen4", true));
    assert_eq!(asked.lock().unwrap()[0]["model"], "qwen4");
}

#[tokio::test]
async fn a_public_server_is_used_only_after_a_choice_of_the_user() {
    let rig = Rig::new(PUBLIC);
    let public = rig.mock("own", ProviderType::OpenAiCompatible);
    rig.mock("claude", ProviderType::ClaudeCli);
    rig.mock("paid", ProviderType::AnthropicApi);
    for account in ["claude", "paid"] {
        rig.route(TaskType::ReplyDrafting, (account, "sonnet"), None);
        assert!(!rig.accounts_in_order(TaskType::ReplyDrafting).contains(&"own".to_string()), "{account}");
    }
    rig.route(TaskType::ReplyDrafting, ("claude", "sonnet"), Some(("own", "qwen4")));
    assert_eq!(rig.accounts_in_order(TaskType::ReplyDrafting)[..2], ["claude", "own"]);
    rig.route(TaskType::ReplyDrafting, ("own", "qwen4"), None);
    rig.router.complete(&rig.db, question(TaskType::ReplyDrafting), None).await.unwrap();
    assert_eq!(public.recorded_calls().len(), 1);
}

#[test]
fn only_an_address_on_this_computer_or_in_a_private_network_is_free() {
    for own in [HOME, "http://127.0.0.1:18080/v1", "http://localhost:11434/v1", "http://LOCALHOST/v1", "https://10.1.2.3/v1", "http://172.16.0.1/v1", "http://172.31.255.1/v1", "http://studio.local:1234/v1", "http://[::1]:8080/v1"] {
        assert!(is_on_own_network(own), "{own}");
    }
    for public in [
        PUBLIC,
        "http://172.32.0.1/v1",
        "http://192.169.1.1/v1",
        "http://8.8.8.8/v1",
        "http://127.0.0.1.example.com/v1",
        "http://localhost.example.com/v1",
        "http://127.0.0.1@models.example/v1",
        "http://models.example/v1?x=.local",
        "http://notlocal/v1",
        "127.0.0.1:8080",
        "",
    ] {
        assert!(!is_on_own_network(public), "{public}");
    }
}

#[tokio::test]
async fn a_text_only_model_never_gets_a_picture_after_the_server_refused_one() {
    let (base, asked) = server(|_, question| {
        let has_picture = question["messages"].to_string().contains("image_url");
        if has_picture { (500, r#"{"error":{"message":"image input is not supported"}}"#.into()) } else { (200, ANSWER.into()) }
    })
    .await;
    let rig = Rig::new(&base);
    let claude = rig.mock("claude", ProviderType::ClaudeCli);
    rig.route(TaskType::PostScoring, ("own", "qwen4"), None);
    rig.route(TaskType::BrowserNavigation, ("own", "qwen4"), None);
    let pictures = || asked.lock().unwrap().iter().filter(|q| q["messages"].to_string().contains("image_url")).count();

    for _ in 0..3 {
        let res = rig.router.complete(&rig.db, question_with_picture(TaskType::PostScoring), None).await.unwrap();
        assert_eq!((res.provider_account_id.as_str(), res.used_fallback), ("own", false), "the text of the post is enough for this work");
    }
    assert_eq!((pictures(), asked.lock().unwrap().len()), (1, 4));
    assert!(!asked.lock().unwrap()[1].to_string().contains("The picture shows a chart."));

    let res = rig.router.complete(&rig.db, question_with_picture(TaskType::BrowserNavigation), None).await.unwrap();
    assert_eq!((res.provider_account_id.as_str(), pictures()), ("claude", 1), "work that needs the picture goes to a model that sees it");
    assert!(claude.recorded_calls()[0].has_images());

    rig.route(TaskType::BrowserNavigation, ("claude", "sonnet"), None);
    assert!(!rig.accounts_in_order(TaskType::BrowserNavigation).contains(&"own".to_string()));
}

#[tokio::test]
async fn after_save_a_model_that_sees_pictures_now_gets_them_again() {
    let sees_pictures = Arc::new(AtomicBool::new(false));
    let is_loaded = sees_pictures.clone();
    let (base, asked) = server(move |path, question| match path {
        "/v1/models" => (404, "no".into()),
        _ if question["messages"].is_null() => (400, QUESTION_IS_EMPTY.into()),
        _ if question.to_string().contains("image_url") && !is_loaded.load(Ordering::SeqCst) => (500, "image input is not supported".into()),
        _ => (200, ANSWER.into()),
    })
    .await;
    let (_dir, state) = app();
    connect(&state, &base, &["my-model"]).await;
    let own = || Some(RouteOverride { provider_account_id: "openai_compatible".into(), model_id: "my-model".into(), reasoning_effort: None, temperature: None });
    let look = || state.llm_router.complete(&state.db, question_with_picture(TaskType::BrowserNavigation), own());
    assert_eq!(look().await.unwrap_err().kind, LlmErrorKind::UnsupportedCapability);
    assert_eq!((look().await.is_err(), asked.lock().unwrap().len()), (true, 1), "the app knows that this model sees no pictures");

    sees_pictures.store(true, Ordering::SeqCst);
    let saved = connect(&state, &base, &[]).await;

    assert!(saved.models[0].capabilities.vision);
    assert_eq!(look().await.unwrap().text, "from my server");
}
