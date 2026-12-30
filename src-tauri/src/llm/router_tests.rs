use super::*;
use crate::llm::fallback::ModelFix;
use crate::llm::providers::mock::MockLlmProvider;
use crate::llm::repo::{ProviderAccountConfig, TaskModelRoutePatch};
use crate::llm::{BillingLane, LlmContentPart, LlmRole, ProviderCapabilities, ProviderType};
use crate::storage::open;
use serde_json::json;
use tempfile::tempdir;

fn setup() -> (tempfile::TempDir, Mutex<Connection>, LlmRouter) {
    let dir = tempdir().unwrap();
    let (conn, _) = open(&dir.path().join("a.db"), &dir.path().join("b")).unwrap();
    (dir, Mutex::new(conn), LlmRouter::new())
}

fn add_account(db: &Mutex<Connection>, id: &str, pt: ProviderType) {
    let conn = db.lock().unwrap();
    repo::upsert_provider_account(
        &conn,
        &ProviderAccount {
            id: id.into(),
            provider_type: pt,
            label: format!("{id} label"),
            keychain_ref: None,
            billing_lane: pt.billing_lane(),
            status: "connected".into(),
            last_verified_at: None,
            last_error: None,
            config: ProviderAccountConfig::default(),
        },
    )
    .unwrap();
}

fn basic_req(task: TaskType) -> LlmRequest {
    LlmRequest {
        task_type: task,
        model_id: String::new(),
        system_prompt: None,
        messages: vec![LlmMessage::user_text("hi")],
        temperature: None,
        reasoning_effort: None,
        max_tokens: None,
        json_schema: None,
        prompt_version: Some(1),
    }
}

#[tokio::test]
async fn unset_route_guard_blocks_cleanly_without_silent_fallback() {
    let (_d, db, router) = setup();
    let err = router
        .complete(&db, basic_req(TaskType::BrowserNavigation), None)
        .await
        .unwrap_err();
    assert_eq!(err.kind, LlmErrorKind::UnsetRoute);
    assert!(err.message.contains("Browser Navigation"));
}

#[tokio::test]
async fn malformed_json_retries_once_and_validates() {
    let (_d, db, router) = setup();
    add_account(&db, "p1", ProviderType::ClaudeCli);
    {
        let conn = db.lock().unwrap();
        repo::save_task_route(
            &conn,
            TaskModelRoutePatch {
                task_type: TaskType::PostScoring,
                provider_account_id: Some("p1".into()),
                model_id: Some("sonnet".into()),
                reasoning_effort: None,
                temperature: None,
                fallback_account_id: None,
                fallback_model_id: None,
                max_calls_per_hour: None,
            },
        )
        .unwrap();
    }

    let mock = Arc::new(MockLlmProvider::new(
        "p1",
        ProviderType::ClaudeCli,
        ProviderCapabilities { vision: true, json_schema: true, streaming: true, thinking: true },
    ));
    mock.push_ok("not json");
    mock.push_ok(r#"{"score": 88}"#);
    router.register_provider(mock.clone());

    let mut req = basic_req(TaskType::PostScoring);
    req.json_schema = Some(JsonSchemaSpec {
        name: "score".into(),
        schema: json!({
            "type": "object",
            "required": ["score"],
            "properties": { "score": { "type": "number" } }
        }),
    });
    let res = router.complete(&db, req, None).await.unwrap();
    assert_eq!(res.structured_json.unwrap()["score"], 88);
    assert_eq!(mock.recorded_calls().len(), 2, "retried exactly once");

    mock.push_ok("bad 1");
    mock.push_ok("bad 2");
    let mut req2 = basic_req(TaskType::PostScoring);
    req2.json_schema = Some(JsonSchemaSpec {
        name: "score".into(),
        schema: json!({ "type": "object", "required": ["score"] }),
    });
    let err = router.complete(&db, req2, None).await.unwrap_err();
    assert_eq!(err.kind, LlmErrorKind::SchemaValidation);
}

fn route(db: &Mutex<Connection>, task: TaskType, primary: (&str, &str), fallback: Option<(&str, &str)>) {
    let conn = db.lock().unwrap();
    let patch = TaskModelRoutePatch {
        task_type: task,
        provider_account_id: Some(primary.0.into()),
        model_id: Some(primary.1.into()),
        reasoning_effort: Some("high".into()),
        temperature: None,
        fallback_account_id: fallback.map(|f| f.0.into()),
        fallback_model_id: fallback.map(|f| f.1.into()),
        max_calls_per_hour: None,
    };
    repo::save_task_route(&conn, patch).unwrap();
}

fn mock(router: &LlmRouter, id: &str, pt: ProviderType) -> Arc<MockLlmProvider> {
    let m = Arc::new(MockLlmProvider::new(id, pt, ProviderCapabilities { vision: pt != ProviderType::GrokWeb, json_schema: true, streaming: true, thinking: true }));
    router.register_provider(m.clone());
    m
}

fn fail(kind: LlmErrorKind) -> LlmError {
    LlmError::new(kind, "it failed")
}

fn status_of(db: &Mutex<Connection>, id: &str) -> String {
    repo::get_provider_account(&db.lock().unwrap(), id).unwrap().unwrap().status
}

#[tokio::test]
async fn the_next_usable_model_answers_when_the_chosen_provider_has_no_key() {
    let (_d, db, router) = setup();
    for (id, pt) in [("api", ProviderType::AnthropicApi), ("grok_tab", ProviderType::GrokWeb), ("sub", ProviderType::ClaudeCli), ("xai", ProviderType::XaiApi)] {
        add_account(&db, id, pt);
    }
    route(&db, TaskType::ReplyDrafting, ("xai", "grok-4.6"), None);
    let xai = mock(&router, "xai", ProviderType::XaiApi);
    let api = mock(&router, "api", ProviderType::AnthropicApi);
    let sub = mock(&router, "sub", ProviderType::ClaudeCli);
    let grok_tab = mock(&router, "grok_tab", ProviderType::GrokWeb);
    xai.push_err(fail(LlmErrorKind::AuthExpired));

    for _ in 0..5 {
        let res = router.complete(&db, basic_req(TaskType::ReplyDrafting), None).await.unwrap();
        assert_eq!((res.provider_account_id.as_str(), res.model_id.as_str(), res.used_fallback), ("sub", "sonnet", true));
        assert_eq!(res.fallback_reason.as_deref(), Some("it failed"));
    }
    assert_eq!(xai.recorded_calls().len(), 1, "a provider that failed is not asked again for each request");
    assert_eq!((sub.recorded_calls().len(), api.recorded_calls().len(), grok_tab.recorded_calls().len()), (5, 0, 0));
    assert_eq!(sub.recorded_calls()[0].reasoning_effort, None, "the effort belongs to the chosen model");
    assert_eq!((status_of(&db, "xai"), status_of(&db, "sub")), ("needs_login".to_string(), "connected".to_string()));
    assert_eq!(router.problem(&db.lock().unwrap(), TaskType::ReplyDrafting).unwrap(), None);
}

#[tokio::test]
async fn another_model_of_the_same_account_answers_when_only_the_model_is_down() {
    let (_d, db, router) = setup();
    add_account(&db, "xai", ProviderType::XaiApi);
    add_account(&db, "cli", ProviderType::ClaudeCli);
    route(&db, TaskType::PostScoring, ("xai", "grok-retired"), None);
    let xai = mock(&router, "xai", ProviderType::XaiApi);
    let cli = mock(&router, "cli", ProviderType::ClaudeCli);
    xai.push_err(fail(LlmErrorKind::ProviderDown));
    for _ in 0..3 {
        let res = router.complete(&db, basic_req(TaskType::PostScoring), None).await.unwrap();
        assert_eq!((res.provider_account_id.as_str(), res.model_id.as_str()), ("xai", "grok-4.6"));
    }
    let asked: Vec<String> = xai.recorded_calls().iter().map(|c| c.model_id.clone()).collect();
    assert_eq!(asked, vec!["grok-retired", "grok-4.6", "grok-4.6", "grok-4.6"]);
    assert_eq!(cli.recorded_calls().len(), 0);
}

#[tokio::test]
async fn a_subscription_never_changes_to_a_paid_account_that_the_user_did_not_choose() {
    let (_d, db, router) = setup();
    add_account(&db, "sub", ProviderType::XaiOAuth);
    add_account(&db, "api", ProviderType::XaiApi);
    route(&db, TaskType::ReplyDrafting, ("sub", "grok-4.6"), None);
    let sub = mock(&router, "sub", ProviderType::XaiOAuth);
    let api = mock(&router, "api", ProviderType::XaiApi);
    for _ in 0..2 {
        sub.push_err(LlmError::new(LlmErrorKind::RateLimited, "429 quota"));
    }
    let err = router.complete(&db, basic_req(TaskType::ReplyDrafting), None).await.unwrap_err();
    assert_eq!((err.kind, api.recorded_calls().len()), (LlmErrorKind::RateLimited, 0));
    let problem = router.problem(&db.lock().unwrap(), TaskType::ReplyDrafting).unwrap().unwrap();
    assert_eq!((problem.message.as_str(), problem.fix), ("sub label is at its usage limit.", ModelFix::OpenModels));

    route(&db, TaskType::ReplyDrafting, ("sub", "grok-4.6"), Some(("api", "grok-4.6")));
    let res = router.complete(&db, basic_req(TaskType::ReplyDrafting), None).await.unwrap();
    assert_eq!((res.billing_lane, res.used_fallback), (BillingLane::Api, true));
    assert_eq!(router.problem(&db.lock().unwrap(), TaskType::ReplyDrafting).unwrap(), None);
}

#[tokio::test]
async fn one_bad_request_does_not_stop_a_good_model() {
    let (_d, db, router) = setup();
    add_account(&db, "api", ProviderType::AnthropicApi);
    route(&db, TaskType::PostScoring, ("api", "claude-sonnet-4-5"), None);
    let api = mock(&router, "api", ProviderType::AnthropicApi);
    for _ in 0..2 {
        api.push_err(LlmError::new(LlmErrorKind::RequestRejected, "HTTP 400 Bad Request: Could not process image"));
    }
    let err = router.complete(&db, basic_req(TaskType::PostScoring), None).await.unwrap_err();
    assert_eq!((err.kind, api.recorded_calls().len()), (LlmErrorKind::RequestRejected, 2));
    assert_eq!(router.problem(&db.lock().unwrap(), TaskType::PostScoring).unwrap(), None);
    let next = router.complete(&db, basic_req(TaskType::PostScoring), None).await.unwrap();
    assert_eq!((next.model_id.as_str(), next.used_fallback), ("claude-sonnet-4-5", false));
}

#[tokio::test]
async fn one_clear_problem_with_one_fix_remains_when_no_model_works() {
    let (_d, db, router) = setup();
    add_account(&db, "cli", ProviderType::ClaudeCli);
    add_account(&db, "xai", ProviderType::XaiOAuth);
    route(&db, TaskType::ReplyDrafting, ("cli", "sonnet"), None);
    let cli = mock(&router, "cli", ProviderType::ClaudeCli);
    let xai = mock(&router, "xai", ProviderType::XaiOAuth);
    cli.push_err(fail(LlmErrorKind::NotLoggedIn));
    xai.push_err(fail(LlmErrorKind::Offline));

    let err = router.complete(&db, basic_req(TaskType::ReplyDrafting), None).await.unwrap_err();
    assert_eq!((err.kind, err.task_type), (LlmErrorKind::NotLoggedIn, Some(TaskType::ReplyDrafting)));
    let problem = router.problem(&db.lock().unwrap(), TaskType::ReplyDrafting).unwrap().unwrap();
    assert_eq!(problem.message, "cli label needs a new sign-in or API key.");
    assert_eq!((problem.fix, problem.account_id.as_str()), (ModelFix::OpenModels, "cli"));

    cli.push_err(fail(LlmErrorKind::NotLoggedIn));
    assert!(router.complete(&db, basic_req(TaskType::ReplyDrafting), None).await.is_err());
    assert_eq!((cli.recorded_calls().len(), xai.recorded_calls().len()), (2, 1), "a click asks the chosen model again, not all of them");

    router.health_check_account("cli").await.unwrap();
    assert_eq!(router.problem(&db.lock().unwrap(), TaskType::ReplyDrafting).unwrap(), None, "a good check removes the problem");
    assert_eq!(router.complete(&db, basic_req(TaskType::ReplyDrafting), None).await.unwrap().provider_account_id, "cli");
}

#[tokio::test]
async fn a_model_that_the_user_picked_is_not_replaced() {
    let (_d, db, router) = setup();
    add_account(&db, "cli", ProviderType::ClaudeCli);
    add_account(&db, "xai", ProviderType::XaiApi);
    route(&db, TaskType::ReplyDrafting, ("cli", "sonnet"), None);
    let cli = mock(&router, "cli", ProviderType::ClaudeCli);
    let xai = mock(&router, "xai", ProviderType::XaiApi);
    xai.push_err(fail(LlmErrorKind::RateLimited));
    let picked = RouteOverride { provider_account_id: "xai".into(), model_id: "grok-4.6".into(), reasoning_effort: None, temperature: None };
    let err = router.complete(&db, basic_req(TaskType::ReplyDrafting), Some(picked)).await.unwrap_err();
    assert_eq!(err.kind, LlmErrorKind::RateLimited);
    assert_eq!(cli.recorded_calls().len(), 0);
}

#[tokio::test]
async fn the_fallback_of_the_user_comes_before_all_other_models() {
    let (_d, db, router) = setup();
    add_account(&db, "sub", ProviderType::XaiOAuth);
    add_account(&db, "cli", ProviderType::ClaudeCli);
    add_account(&db, "api", ProviderType::XaiApi);
    route(&db, TaskType::ReplyDrafting, ("sub", "grok-4.6"), Some(("api", "grok-4.6")));
    let sub = mock(&router, "sub", ProviderType::XaiOAuth);
    mock(&router, "cli", ProviderType::ClaudeCli);
    mock(&router, "api", ProviderType::XaiApi).push_ok("from api");
    sub.push_err(LlmError::new(LlmErrorKind::RateLimited, "429 quota"));
    let res = router.complete(&db, basic_req(TaskType::ReplyDrafting), None).await.unwrap();
    assert_eq!((res.text.as_str(), res.used_fallback, res.billing_lane), ("from api", true, BillingLane::Api));
    assert!(res.fallback_reason.unwrap().contains("429"));
}

#[tokio::test]
async fn a_text_only_model_still_scores_posts_with_pictures() {
    let (_d, db, router) = setup();
    add_account(&db, "xai", ProviderType::XaiApi);
    route(&db, TaskType::PostScoring, ("xai", "grok-3-mini"), None);
    let xai = mock(&router, "xai", ProviderType::XaiApi);
    let with_image = |task| {
        let mut req = basic_req(task);
        req.messages[0].parts.push(LlmContentPart::ImageBase64 { media_type: "image/jpeg".into(), data_base64: "AA==".into() });
        req
    };
    assert!(router.complete(&db, with_image(TaskType::PostScoring), None).await.is_ok());
    let sent = &xai.recorded_calls()[0];
    assert_eq!((sent.model_id.as_str(), sent.has_images(), sent.messages[0].text_content().as_str()), ("grok-3-mini", false, "hi"));

    route(&db, TaskType::BrowserNavigation, ("xai", "grok-3-mini"), None);
    let res = router.complete(&db, with_image(TaskType::BrowserNavigation), None).await.unwrap();
    assert_eq!(res.model_id, "grok-4.6", "work that needs the picture goes to a model that sees it");
    assert!(xai.recorded_calls()[1].has_images());
}

#[tokio::test]
async fn rate_guard_and_vision_capability_are_enforced() {
    let (_d, db, router) = setup();
    add_account(&db, "web", ProviderType::GrokWeb);
    {
        let conn = db.lock().unwrap();
        repo::save_task_route(
            &conn,
            TaskModelRoutePatch {
                task_type: TaskType::DashboardBuilder,
                provider_account_id: Some("web".into()),
                model_id: Some("grok-web".into()),
                reasoning_effort: None,
                temperature: None,
                fallback_account_id: None,
                fallback_model_id: None,
                max_calls_per_hour: Some(1),
            },
        )
        .unwrap();
    }
    let web_mock = Arc::new(MockLlmProvider::new(
        "web",
        ProviderType::GrokWeb,
        ProviderCapabilities { vision: false, json_schema: false, streaming: false, thinking: true },
    ));
    web_mock.push_ok("first");
    router.register_provider(web_mock);

    let mut vis = basic_req(TaskType::DashboardBuilder);
    vis.messages = vec![LlmMessage {
        role: LlmRole::User,
        parts: vec![LlmContentPart::ImageBase64 {
            media_type: "image/png".into(),
            data_base64: "AA==".into(),
        }],
    }];
    let vis_err = router.complete(&db, vis, None).await.unwrap_err();
    assert_eq!(vis_err.kind, LlmErrorKind::UnsupportedCapability);

    assert!(router.complete(&db, basic_req(TaskType::DashboardBuilder), None).await.is_ok());
    let rate_err = router.complete(&db, basic_req(TaskType::DashboardBuilder), None).await.unwrap_err();
    assert_eq!(rate_err.kind, LlmErrorKind::RateGuardBlocked);
    let problem = router.problem(&db.lock().unwrap(), TaskType::DashboardBuilder).unwrap().unwrap();
    assert_eq!(problem.message, "The AI is at the hourly limit that you set.");
}

#[tokio::test]
async fn complete_json_for_task_supports_format_extraction_and_ogc_generation() {
    let (_dir, db, router) = setup();
    add_account(&db, "p1", ProviderType::AnthropicApi);
    {
        let conn = db.lock().unwrap();
        for task in [TaskType::FormatExtraction, TaskType::OgcGeneration] {
            repo::save_task_route(
                &conn,
                TaskModelRoutePatch {
                    task_type: task,
                    provider_account_id: Some("p1".into()),
                    model_id: Some("m1".into()),
                    reasoning_effort: None,
                    temperature: None,
                    fallback_account_id: None,
                    fallback_model_id: None,
                    max_calls_per_hour: None,
                },
            )
            .unwrap();
        }
    }
    let mock = Arc::new(MockLlmProvider::new(
        "p1",
        ProviderType::AnthropicApi,
        ProviderCapabilities { vision: true, json_schema: true, streaming: false, thinking: false },
    ));
    mock.push_ok("```json\n{\"name\":\"Contrarian Metric\"}\n```");
    mock.push_ok("{\"drafts\":[{\"text\":\"Shipped it.\"}]}");
    router.register_provider(mock);

    let f_out = router
        .complete_json_for_task(&db, "format_extraction", "Extract", "Post text")
        .await
        .unwrap();
    assert_eq!(f_out, "{\"name\":\"Contrarian Metric\"}");

    let o_out = router
        .complete_json_for_task(&db, "ogc_generation", "Draft", "Seed")
        .await
        .unwrap();
    assert!(o_out.contains("Shipped it."));
}
