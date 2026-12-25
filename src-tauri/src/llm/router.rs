//! Central LLM Router (LLM-01, LLM-08, LLM-11, LLM-12, LLM-13, LLM-14, LLM-17, LLM-21).

use super::catalog;
use super::fallback::{self, ModelProblem, RestingModels};
use super::providers::{
    anthropic_api::AnthropicApiProvider, claude_cli::ClaudeCliProvider, grok_web::GrokWebTabProvider,
    xai_api::XaiApiProvider, xai_oauth::XaiOAuthProvider,
};
use super::repo::{self, ProviderAccount, TaskModelRoute, UsageEntry};
use super::schema::{extract_json_value, validate_json_schema};
use super::{
    JsonSchemaSpec, LlmError, LlmErrorKind, LlmMessage, LlmProvider, LlmRawResponse, LlmRequest, LlmResponse,
    ProviderHealth, ProviderStatus, ProviderType, TaskType,
};
use crate::browser::service::BrowserService;
use crate::error::AppResult;
use crate::secrets::SecretsService;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct RouteOverride {
    pub provider_account_id: String,
    pub model_id: String,
    pub reasoning_effort: Option<String>,
    pub temperature: Option<f32>,
}

pub struct LlmRouter {
    providers: Mutex<HashMap<String, Arc<dyn LlmProvider>>>,
    resting: RestingModels,
}

impl Default for LlmRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmRouter {
    pub fn new() -> Self {
        Self {
            providers: Mutex::new(HashMap::new()),
            resting: RestingModels::default(),
        }
    }

    pub fn register_provider(&self, provider: Arc<dyn LlmProvider>) {
        self.providers
            .lock()
            .unwrap()
            .insert(provider.account_id().to_string(), provider);
    }

    pub fn clear_providers(&self) {
        self.providers.lock().unwrap().clear();
    }

    pub fn get_provider(&self, account_id: &str) -> Option<Arc<dyn LlmProvider>> {
        self.providers.lock().unwrap().get(account_id).cloned()
    }

    pub fn build_provider_for_account(
        acct: &ProviderAccount,
        secrets: Arc<SecretsService>,
        browser: Arc<BrowserService>,
    ) -> Arc<dyn LlmProvider> {
        match acct.provider_type {
            ProviderType::ClaudeCli => Arc::new(ClaudeCliProvider::new(
                acct.id.clone(),
                acct.config.cli_binary_path.as_deref().map(PathBuf::from),
            )),
            ProviderType::AnthropicApi => Arc::new(AnthropicApiProvider::new(
                acct.id.clone(),
                acct.keychain_ref.clone().unwrap_or_else(|| format!("provider:{}", acct.id)),
                secrets,
            )),
            ProviderType::XaiOAuth => Arc::new(XaiOAuthProvider::new(
                acct.id.clone(),
                acct.keychain_ref.clone().unwrap_or_else(|| format!("provider:{}", acct.id)),
                acct.config.endpoint_override.clone(),
                secrets,
            )),
            ProviderType::XaiApi => Arc::new(XaiApiProvider::new(
                acct.id.clone(),
                acct.keychain_ref.clone().unwrap_or_else(|| format!("provider:{}", acct.id)),
                secrets,
            )),
            ProviderType::GrokWeb => Arc::new(GrokWebTabProvider::new(acct.id.clone(), browser)),
        }
    }

    /// Rebuilds the in-memory provider registry from SQLite `provider_accounts`.
    pub fn sync_from_db(
        &self,
        conn: &Connection,
        secrets: Arc<SecretsService>,
        browser: Arc<BrowserService>,
    ) -> Result<(), LlmError> {
        let accounts = repo::list_provider_accounts(conn)
            .map_err(|e| LlmError::new(LlmErrorKind::Other, e.to_string()))?;
        let mut map = self.providers.lock().unwrap();
        map.clear();
        for acct in accounts {
            let p = Self::build_provider_for_account(&acct, secrets.clone(), browser.clone());
            map.insert(acct.id, p);
        }
        self.resting.wake_all();
        Ok(())
    }

    pub async fn health_check_account(&self, account_id: &str) -> Result<ProviderStatus, LlmError> {
        let provider = self.get_provider(account_id).ok_or_else(|| {
            LlmError::new(LlmErrorKind::InvalidConfig, "provider account is not registered")
        })?;
        let status = provider.health_check().await?;
        if status.health == ProviderHealth::Connected {
            self.resting.wake_account(account_id);
        }
        Ok(status)
    }

    pub fn problem(&self, conn: &Connection, task: TaskType) -> AppResult<Option<ModelProblem>> {
        let route = repo::get_task_route(conn, task)?;
        let accounts = repo::list_provider_accounts(conn)?;
        let choices = fallback::choices(&route, &accounts, None);
        let Some(primary) = choices.first() else { return Ok(None) };
        let label = accounts.iter().find(|a| a.id == primary.account_id).map_or("The AI provider", |a| a.label.as_str());
        let used = repo::calls_in_last_hour(conn, task)?;
        if route.max_calls_per_hour.is_some_and(|cap| used >= cap) {
            return Ok(Some(ModelProblem::new(&primary.account_id, label, LlmErrorKind::RateGuardBlocked)));
        }
        let now = Instant::now();
        let failures: Option<Vec<LlmError>> = choices.iter().map(|c| self.resting.error(c, now)).collect();
        Ok(failures.and_then(|f| f.first().map(|e| ModelProblem::new(&primary.account_id, label, e.kind))))
    }

    /// Executes an LLM request for `req.task_type` (or an explicit `override_route` for side-by-side comparison).
    pub async fn complete(
        &self,
        db: &Mutex<Connection>,
        mut req: LlmRequest,
        override_route: Option<RouteOverride>,
    ) -> Result<LlmResponse, LlmError> {
        let (route, accounts, calls_last_hour) = {
            let conn = db.lock().unwrap();
            let route = repo::get_task_route(&conn, req.task_type)
                .map_err(|e| LlmError::for_task(LlmErrorKind::Other, req.task_type, e.to_string()))?;
            let accounts = repo::list_provider_accounts(&conn)
                .map_err(|e| LlmError::for_task(LlmErrorKind::Other, req.task_type, e.to_string()))?;
            let calls_last_hour = repo::calls_in_last_hour(&conn, req.task_type).unwrap_or(0);
            (route, accounts, calls_last_hour)
        };

        // 1. Per-task hourly rate guard (LLM-12).
        if let Some(cap) = route.max_calls_per_hour {
            if calls_last_hour >= cap {
                return Err(LlmError::for_task(
                    LlmErrorKind::RateGuardBlocked,
                    req.task_type,
                    format!(
                        "Rate guard blocked {}: {calls_last_hour}/{cap} calls used in the last hour.",
                        req.task_type.label()
                    ),
                ));
            }
        }

        let choices = fallback::choices(&route, &accounts, override_route);
        let Some(primary) = choices.first() else {
            return Err(LlmError::for_task(
                LlmErrorKind::UnsetRoute,
                req.task_type,
                format!("No model is chosen for {}. Pick a provider and model to run this task.", req.task_type.label()),
            ));
        };
        let effort = req.reasoning_effort.take();
        let temperature = req.temperature.take();
        let all_resting = |now| choices.iter().all(|c| self.resting.error(c, now).is_some());
        let must_ask_again = all_resting(Instant::now());
        let mut cause: Option<LlmError> = None;
        for choice in &choices {
            let is_last_hope = must_ask_again && choice == primary;
            if let Some(e) = self.resting.error(choice, Instant::now()).filter(|_| !is_last_hope) {
                cause.get_or_insert(e);
                continue;
            }
            req.model_id = choice.model_id.clone();
            req.reasoning_effort = effort.clone().or_else(|| choice.reasoning_effort.clone());
            req.temperature = temperature.or(choice.temperature);
            let used_fallback = choice != primary;
            match self.execute_on_provider(db, &accounts, &choice.account_id, &req, used_fallback).await {
                Ok((raw, structured, acct)) => {
                    self.resting.answered(choice);
                    return Ok(LlmResponse {
                        text: raw.text,
                        structured_json: structured,
                        model_id: req.model_id,
                        provider_type: acct.provider_type,
                        provider_account_id: acct.id,
                        provider_label: acct.label,
                        billing_lane: acct.billing_lane,
                        usage: raw.usage,
                        latency_ms: raw.latency_ms,
                        used_fallback,
                        fallback_reason: cause.filter(|_| used_fallback).map(|e| e.message),
                        prompt_version: req.prompt_version,
                    });
                }
                Err(e) if e.is_retryable_with_fallback() => {
                    log::warn!("{} with {} of {} failed: {}", req.task_type.label(), choice.model_id, choice.account_id, e.message);
                    self.resting.rest(choice, &e, Instant::now());
                    cause.get_or_insert(e);
                }
                Err(e) => return Err(LlmError::for_task(e.kind, req.task_type, e.message)),
            }
        }
        let cause = cause.unwrap_or_else(|| LlmError::new(LlmErrorKind::ProviderDown, "no connected model answered"));
        Err(LlmError::for_task(cause.kind, req.task_type, cause.message))
    }

    async fn execute_on_provider(
        &self,
        db: &Mutex<Connection>,
        accounts: &[ProviderAccount],
        account_id: &str,
        req: &LlmRequest,
        used_fallback: bool,
    ) -> Result<(LlmRawResponse, Option<Value>, ProviderAccount), LlmError> {
        let acct = accounts.iter().find(|a| a.id == account_id).cloned().ok_or_else(|| {
            LlmError::new(
                LlmErrorKind::InvalidConfig,
                format!("configured provider account {account_id} no longer exists"),
            )
        })?;
        let provider = self.get_provider(account_id).ok_or_else(|| {
            LlmError::new(
                LlmErrorKind::InvalidConfig,
                format!("provider {} is not initialized", acct.label),
            )
        })?;

        let sees_images = provider.capabilities().vision && catalog::infer_capabilities(acct.provider_type, &req.model_id).vision;
        let without_images = if req.has_images() && !sees_images {
            Some(req.without_optional_images().ok_or_else(|| {
                LlmError::new(
                    LlmErrorKind::UnsupportedCapability,
                    format!("{} ({}) does not support vision inputs required by this request.", acct.label, req.model_id),
                )
            })?)
        } else {
            None
        };
        let req = without_images.as_ref().unwrap_or(req);

        let res = self.call_with_schema_retry(provider.as_ref(), req).await;
        match &res {
            Ok((raw, _)) => {
                let conn = db.lock().unwrap();
                let _ = repo::record_usage(
                    &conn,
                    &UsageEntry {
                        task_type: req.task_type,
                        provider_account_id: Some(acct.id.clone()),
                        provider_type: acct.provider_type,
                        model_id: req.model_id.clone(),
                        prompt_version: req.prompt_version,
                        input_tokens: raw.usage.input_tokens,
                        output_tokens: raw.usage.output_tokens,
                        latency_ms: raw.latency_ms,
                        used_fallback,
                        success: true,
                        error_kind: None,
                    },
                );
                set_status(&conn, &acct, "connected", None);
            }
            Err(err) => {
                let conn = db.lock().unwrap();
                let _ = repo::record_usage(
                    &conn,
                    &UsageEntry {
                        task_type: req.task_type,
                        provider_account_id: Some(acct.id.clone()),
                        provider_type: acct.provider_type,
                        model_id: req.model_id.clone(),
                        prompt_version: req.prompt_version,
                        input_tokens: 0,
                        output_tokens: 0,
                        latency_ms: 0,
                        used_fallback,
                        success: false,
                        error_kind: Some(err.error_code().to_string()),
                    },
                );
                if matches!(err.kind, LlmErrorKind::AuthExpired | LlmErrorKind::NotLoggedIn) {
                    set_status(&conn, &acct, "needs_login", Some(&err.message));
                }
            }
        }

        res.map(|(raw, structured)| (raw, structured, acct))
    }

    async fn call_with_schema_retry(
        &self,
        provider: &dyn LlmProvider,
        req: &LlmRequest,
    ) -> Result<(LlmRawResponse, Option<Value>), LlmError> {
        let first = provider.complete(req).await?;
        let Some(spec) = &req.json_schema else {
            return Ok((first, None));
        };

        if let Ok(val) = Self::validate_raw_against_schema(&first, spec) {
            return Ok((first, Some(val)));
        }

        // One bounded retry with exact validation error feedback (LLM-13).
        let err_reason = Self::validate_raw_against_schema(&first, spec)
            .err()
            .unwrap_or_else(|| "invalid JSON".into());
        let mut retry_req = req.clone();
        retry_req
            .messages
            .push(LlmMessage::assistant_text(&first.text));
        retry_req.messages.push(LlmMessage::user_text(format!(
            "Your previous response failed JSON Schema validation ({err_reason}). Return ONLY valid JSON matching schema `{}`.",
            spec.name
        )));

        let second = provider.complete(&retry_req).await?;
        let val = Self::validate_raw_against_schema(&second, spec).map_err(|e| {
            LlmError::new(
                LlmErrorKind::SchemaValidation,
                format!("Structured JSON validation failed after retry: {e}"),
            )
        })?;
        let combined_usage = super::LlmUsage {
            input_tokens: first.usage.input_tokens + second.usage.input_tokens,
            output_tokens: first.usage.output_tokens + second.usage.output_tokens,
        };
        Ok((
            LlmRawResponse {
                text: second.text,
                structured_json: Some(val.clone()),
                usage: combined_usage,
                latency_ms: first.latency_ms + second.latency_ms,
            },
            Some(val),
        ))
    }

    fn validate_raw_against_schema(raw: &LlmRawResponse, spec: &JsonSchemaSpec) -> Result<Value, String> {
        let value = match &raw.structured_json {
            Some(v) => v.clone(),
            None => extract_json_value(&raw.text)?,
        };
        validate_json_schema(&spec.schema, &value).map_err(|errs| errs.join("; "))?;
        Ok(value)
    }

    /// Clean JSON completion helper for downstream feature adapters (e.g. Phase 5 `formats::llm::StructuredLlm`).
    /// Routes by task slot string (`"format_extraction"`, `"ogc_generation"`, etc.), enforces unset-route
    /// and rate-limit guards, extracts clean JSON if fence-wrapped, and returns the serialized JSON string.
    pub async fn complete_json_for_task(
        &self,
        db: &Mutex<Connection>,
        task_name: &str,
        system_prompt: &str,
        user_prompt: &str,
    ) -> Result<String, LlmError> {
        self.complete_json_for_task_versioned(db, task_name, system_prompt, user_prompt, None).await
    }

    /// Same as [`Self::complete_json_for_task`], logging which prompt version produced the text (LLM-19).
    pub async fn complete_json_for_task_versioned(
        &self,
        db: &Mutex<Connection>,
        task_name: &str,
        system_prompt: &str,
        user_prompt: &str,
        prompt_version: Option<u32>,
    ) -> Result<String, LlmError> {
        let task_type = TaskType::parse(task_name).ok_or_else(|| {
            LlmError::new(
                LlmErrorKind::InvalidConfig,
                format!("unknown LLM task slot '{task_name}'"),
            )
        })?;
        let req = LlmRequest {
            task_type,
            model_id: String::new(),
            system_prompt: (!system_prompt.trim().is_empty()).then(|| system_prompt.to_string()),
            messages: vec![LlmMessage::user_text(user_prompt)],
            temperature: None,
            reasoning_effort: None,
            max_tokens: None,
            json_schema: None,
            prompt_version,
        };
        let resp = self.complete(db, req, None).await?;
        if let Some(v) = resp.structured_json {
            return Ok(v.to_string());
        }
        Ok(extract_json_value(&resp.text)
            .map(|v| v.to_string())
            .unwrap_or(resp.text))
    }
}

fn set_status(conn: &Connection, acct: &ProviderAccount, status: &str, error: Option<&str>) {
    if acct.status == status {
        return;
    }
    if let Err(e) = repo::update_provider_status(conn, &acct.id, status, None, error) {
        log::warn!("could not store the status of {}: {e}", acct.label);
    }
}

pub fn unset_route_tasks(routes: &[TaskModelRoute]) -> Vec<TaskType> {
    routes
        .iter()
        .filter(|r| r.provider_account_id.is_none() || r.model_id.is_none())
        .map(|r| r.task_type)
        .collect()
}

#[cfg(test)]
#[path = "router_tests.rs"]
mod tests;
