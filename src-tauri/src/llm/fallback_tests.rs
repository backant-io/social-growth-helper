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
    for kind in [Offline, ProviderDown, AuthExpired, NotLoggedIn, RateLimited, RateGuardBlocked, UnsetRoute, UnsupportedCapability, SchemaValidation, InvalidConfig, BrowserNotRunning, Other] {
        let message = ModelProblem::new("a", "Claude", kind).message;
        assert!(message.ends_with('.') && message.matches(". ").count() == 0, "{message}");
    }
}
