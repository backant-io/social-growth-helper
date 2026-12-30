use super::repo::{ProviderAccount, TaskModelRoute};
use super::router::RouteOverride;
use super::{catalog, LlmError, LlmErrorKind, ProviderType, TaskType};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const REST_AFTER_FAILURE: Duration = Duration::from_secs(300);
const REJECTIONS_BEFORE_REST: u32 = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct ModelChoice {
    pub account_id: String,
    pub model_id: String,
    pub reasoning_effort: Option<String>,
    pub temperature: Option<f32>,
}

impl ModelChoice {
    fn new(account_id: &str, model_id: &str, reasoning_effort: Option<String>, temperature: Option<f32>) -> Self {
        Self { account_id: account_id.into(), model_id: model_id.into(), reasoning_effort, temperature }
    }

    fn is_same_model(&self, other: &Self) -> bool {
        self.account_id == other.account_id && self.model_id == other.model_id
    }
}

fn needs_the_user_first(account: &ProviderAccount) -> bool {
    match account.status.as_str() {
        "needs_key" => account.provider_type != ProviderType::ClaudeCli,
        status => matches!(status, "disconnected" | "needs_login" | "expired"),
    }
}

fn default_model(account: &ProviderAccount, task: TaskType, except: Option<&str>) -> Option<String> {
    catalog::models_of(account, &[])
        .into_iter()
        .find(|m| Some(m.id.as_str()) != except && (m.capabilities.vision || !task.requires_vision()))
        .map(|m| m.id)
}

fn unattended_choices(primary: &ModelChoice, accounts: &[ProviderAccount], task: TaskType, temperature: Option<f32>) -> Vec<ModelChoice> {
    let is_paid_already = accounts.iter().any(|a| a.id == primary.account_id && a.costs_per_request());
    let may_change_to = |a: &ProviderAccount| !a.costs_per_request() || (is_paid_already && a.provider_type != ProviderType::OpenAiCompatible);
    let mut usable: Vec<&ProviderAccount> = accounts
        .iter()
        .filter(|a| a.provider_type != ProviderType::GrokWeb)
        .filter(|a| a.id == primary.account_id || (!needs_the_user_first(a) && may_change_to(a)))
        .collect();
    usable.sort_by_key(|a| (a.id != primary.account_id, a.costs_per_request()));
    usable
        .into_iter()
        .filter_map(|a| {
            let failed = (a.id == primary.account_id).then_some(primary.model_id.as_str());
            default_model(a, task, failed).map(|m| ModelChoice::new(&a.id, &m, None, temperature))
        })
        .collect()
}

pub fn choices(route: &TaskModelRoute, accounts: &[ProviderAccount], picked_by_user: Option<RouteOverride>) -> Vec<ModelChoice> {
    let is_picked = picked_by_user.is_some();
    let primary = match picked_by_user {
        Some(o) => ModelChoice::new(&o.provider_account_id, &o.model_id, o.reasoning_effort.or(route.reasoning_effort.clone()), o.temperature.or(route.temperature)),
        None => match (&route.provider_account_id, &route.model_id) {
            (Some(a), Some(m)) => ModelChoice::new(a, m, route.reasoning_effort.clone(), route.temperature),
            _ => return vec![],
        },
    };
    let mut rest = vec![];
    if let (Some(a), Some(m)) = (&route.fallback_account_id, &route.fallback_model_id) {
        rest.push(ModelChoice::new(a, m, primary.reasoning_effort.clone(), primary.temperature));
    }
    if !is_picked {
        rest.extend(unattended_choices(&primary, accounts, route.task_type, route.temperature));
    }
    let mut out = vec![primary];
    for choice in rest {
        if !out.iter().any(|c| c.is_same_model(&choice)) {
            out.push(choice);
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Scope {
    Account(String),
    Model(String, String),
}

fn scope_of(kind: LlmErrorKind, choice: &ModelChoice) -> Option<Scope> {
    match kind {
        LlmErrorKind::ProviderDown | LlmErrorKind::RateLimited | LlmErrorKind::RequestRejected => Some(Scope::Model(choice.account_id.clone(), choice.model_id.clone())),
        LlmErrorKind::Offline | LlmErrorKind::AuthExpired | LlmErrorKind::NotLoggedIn | LlmErrorKind::InvalidConfig | LlmErrorKind::BrowserNotRunning => {
            Some(Scope::Account(choice.account_id.clone()))
        }
        LlmErrorKind::UnsupportedCapability | LlmErrorKind::RateGuardBlocked | LlmErrorKind::UnsetRoute | LlmErrorKind::SchemaValidation | LlmErrorKind::Other => None,
    }
}

#[derive(Default)]
pub struct RestingModels {
    failures: Mutex<HashMap<Scope, (Instant, LlmError)>>,
    rejections: Mutex<HashMap<Scope, u32>>,
}

impl RestingModels {
    pub fn rest(&self, choice: &ModelChoice, error: &LlmError, now: Instant) {
        let Some(scope) = scope_of(error.kind, choice) else { return };
        if error.kind == LlmErrorKind::RequestRejected && self.count_rejection(&scope) < REJECTIONS_BEFORE_REST {
            return;
        }
        self.failures.lock().unwrap().insert(scope, (now + REST_AFTER_FAILURE, error.clone()));
    }

    fn count_rejection(&self, scope: &Scope) -> u32 {
        let mut rejections = self.rejections.lock().unwrap();
        let count = rejections.entry(scope.clone()).or_default();
        *count += 1;
        *count
    }

    pub fn error(&self, choice: &ModelChoice, now: Instant) -> Option<LlmError> {
        let failures = self.failures.lock().unwrap();
        [Scope::Account(choice.account_id.clone()), Scope::Model(choice.account_id.clone(), choice.model_id.clone())]
            .iter()
            .find_map(|scope| failures.get(scope).filter(|(until, _)| now < *until).map(|(_, e)| e.clone()))
    }

    pub fn answered(&self, choice: &ModelChoice) {
        let model = Scope::Model(choice.account_id.clone(), choice.model_id.clone());
        self.rejections.lock().unwrap().remove(&model);
        let mut failures = self.failures.lock().unwrap();
        failures.remove(&Scope::Account(choice.account_id.clone()));
        failures.remove(&model);
    }

    pub fn wake_account(&self, id: &str) {
        let is_other = |scope: &Scope| match scope {
            Scope::Account(account) | Scope::Model(account, _) => account != id,
        };
        self.failures.lock().unwrap().retain(|scope, _| is_other(scope));
        self.rejections.lock().unwrap().retain(|scope, _| is_other(scope));
    }

    pub fn wake_all(&self) {
        self.failures.lock().unwrap().clear();
        self.rejections.lock().unwrap().clear();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelFix {
    OpenModels,
    TryAgain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelProblem {
    pub message: String,
    pub fix: ModelFix,
    pub account_id: String,
}

impl ModelProblem {
    pub fn new(account_id: &str, label: &str, kind: LlmErrorKind) -> Self {
        let (message, fix) = match kind {
            LlmErrorKind::AuthExpired | LlmErrorKind::NotLoggedIn => (format!("{label} needs a new sign-in or API key."), ModelFix::OpenModels),
            LlmErrorKind::InvalidConfig => (format!("{label} must be set up again."), ModelFix::OpenModels),
            LlmErrorKind::RateLimited => (format!("{label} is at its usage limit."), ModelFix::OpenModels),
            LlmErrorKind::RequestRejected => (format!("{label} does not accept the requests of the app."), ModelFix::OpenModels),
            LlmErrorKind::BrowserNotRunning => (format!("{label} needs the X window, and it is closed."), ModelFix::OpenModels),
            LlmErrorKind::UnsetRoute | LlmErrorKind::UnsupportedCapability => (format!("{label} has no model for this work."), ModelFix::OpenModels),
            LlmErrorKind::RateGuardBlocked => ("The AI is at the hourly limit that you set.".to_string(), ModelFix::OpenModels),
            LlmErrorKind::Offline => (format!("{label} cannot be reached from this computer."), ModelFix::TryAgain),
            LlmErrorKind::ProviderDown | LlmErrorKind::SchemaValidation | LlmErrorKind::Other => (format!("{label} does not answer."), ModelFix::TryAgain),
        };
        Self { message, fix, account_id: account_id.into() }
    }
}

#[cfg(test)]
#[path = "fallback_tests.rs"]
mod tests;
