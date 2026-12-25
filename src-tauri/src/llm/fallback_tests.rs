use super::*;

fn choice(account: &str, model: &str) -> ModelChoice {
    ModelChoice::new(account, model, None, None)
}

#[test]
fn a_failed_model_rests_for_a_limited_time() {
    let resting = RestingModels::default();
    let start = Instant::now();
    let error = LlmError::new(LlmErrorKind::ProviderDown, "503");
    resting.rest(&choice("a", "big"), &error, start);
    let just_before = start + REST_AFTER_FAILURE - Duration::from_secs(1);
    assert!(resting.error(&choice("a", "big"), just_before).is_some());
    assert!(resting.error(&choice("a", "small"), just_before).is_none(), "the other model of the account can work");
    assert!(resting.error(&choice("a", "big"), start + REST_AFTER_FAILURE).is_none());
}

#[test]
fn a_model_rests_only_after_it_rejects_request_after_request() {
    let resting = RestingModels::default();
    let now = Instant::now();
    let rejected = LlmError::new(LlmErrorKind::RequestRejected, "400");
    let model = choice("a", "big");
    for _ in 0..2 {
        resting.rest(&model, &rejected, now);
        resting.rest(&model, &rejected, now);
        assert!(resting.error(&model, now).is_none(), "some bad requests do not make a bad model");
        resting.answered(&model);
    }
    for _ in 0..3 {
        resting.rest(&model, &rejected, now);
    }
    assert!(resting.error(&model, now).is_some(), "a model that accepts nothing must not fail for each post");
    resting.wake_account("a");
    resting.rest(&model, &rejected, now);
    assert!(resting.error(&model, now).is_none());
}

#[test]
fn the_text_of_a_failure_tells_a_bad_request_from_a_bad_provider() {
    use crate::llm::{kind_of_cli_failure, kind_of_http_failure};
    let image = r#"{"type":"error","error":{"type":"invalid_request_error","message":"Could not process image"}}"#;
    for (status, body, want) in [
        (400, image, LlmErrorKind::RequestRejected),
        (413, "request_too_large", LlmErrorKind::RequestRejected),
        (400, "Your credit balance is too low to access the API", LlmErrorKind::RateLimited),
        (400, "You have reached your specified API usage limits", LlmErrorKind::RateLimited),
        (400, r#"{"error":"Model not found: grok-old"}"#, LlmErrorKind::ProviderDown),
        (404, "not_found_error", LlmErrorKind::ProviderDown),
        (529, "overloaded_error", LlmErrorKind::ProviderDown),
    ] {
        assert_eq!(kind_of_http_failure(status, body), want, "{status} {body}");
    }
    assert_eq!(kind_of_cli_failure(&format!("API Error: 400 {image}")), LlmErrorKind::RequestRejected);
    assert_eq!(kind_of_cli_failure("API Error: 500 internal"), LlmErrorKind::ProviderDown);
}

#[test]
fn an_account_without_a_key_rests_with_all_its_models() {
    let resting = RestingModels::default();
    let now = Instant::now();
    resting.rest(&choice("a", "big"), &LlmError::new(LlmErrorKind::AuthExpired, "no key"), now);
    assert!(resting.error(&choice("a", "small"), now).is_some());
    assert!(resting.error(&choice("b", "big"), now).is_none());
    resting.answered(&choice("a", "small"));
    assert!(resting.error(&choice("a", "big"), now).is_none());
}

#[test]
fn each_failure_gives_one_sentence() {
    use LlmErrorKind::*;
    for kind in [Offline, ProviderDown, RequestRejected, AuthExpired, NotLoggedIn, RateLimited, RateGuardBlocked, UnsetRoute, UnsupportedCapability, SchemaValidation, InvalidConfig, BrowserNotRunning, Other] {
        let message = ModelProblem::new("a", "Claude", kind).message;
        assert!(message.ends_with('.') && message.matches(". ").count() == 0, "{message}");
    }
}
