use std::path::PathBuf;
use std::sync::Arc;

use tauri::State;

use crate::browser::service::BrowserService;
use crate::commands::{health_status_str, sync_router_from_db, to_account_view, ProviderAccountView};
use crate::error::{AppError, AppResult};
use crate::llm::catalog::{self, ModelInfo};
use crate::llm::providers::anthropic_api::AnthropicApiProvider;
use crate::llm::providers::claude_cli::ClaudeCliProvider;
use crate::llm::providers::grok_web::GrokWebTabProvider;
use crate::llm::providers::openai_compat::OpenAiCompatProvider;
use crate::llm::providers::xai_api::XaiApiProvider;
use crate::llm::providers::xai_oauth::XaiOAuthProvider;
use crate::llm::repo::{self as llm_repo, ProviderAccount};
use crate::llm::{BillingLane, LlmProvider, ProviderHealth, ProviderStatus, ProviderType};
use crate::secrets::SecretsService;
use crate::state::AppState;
use crate::util::now_rfc3339;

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
        ProviderType::OpenAiCompatible => Arc::new(OpenAiCompatProvider::new(
            acct.id.clone(),
            acct.config.endpoint_override.clone().unwrap_or_default(),
            acct.keychain_ref.clone(),
            secrets,
        )
        .with_typed_models(&acct.config.custom_models)),
    }
}

pub(crate) async fn refresh_provider_models_inner(
    state: &AppState,
    account_id: &str,
) -> AppResult<Vec<ModelInfo>> {
    let mut acct = {
        let db = state.db.lock().unwrap();
        llm_repo::get_provider_account(&db, account_id)?
            .ok_or_else(|| AppError::Validation("provider account not found".into()))?
    };
    let remote = match acct.provider_type {
        ProviderType::XaiApi => {
            let kref = acct
                .keychain_ref
                .as_deref()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .ok_or_else(|| {
                    AppError::Llm(crate::llm::LlmError::new(
                        crate::llm::LlmErrorKind::NotLoggedIn,
                        "no xAI API key stored for this account",
                    ))
                })?
                .to_string();
            let p = XaiApiProvider::new(acct.id.clone(), kref, state.secrets.clone());
            p.fetch_model_ids().await.map_err(AppError::Llm)?
        }
        ProviderType::AnthropicApi => {
            let kref = acct
                .keychain_ref
                .as_deref()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .ok_or_else(|| {
                    AppError::Llm(crate::llm::LlmError::new(
                        crate::llm::LlmErrorKind::NotLoggedIn,
                        "no Anthropic API key stored for this account",
                    ))
                })?
                .to_string();
            let p = AnthropicApiProvider::new(acct.id.clone(), kref, state.secrets.clone());
            p.fetch_model_ids().await.map_err(AppError::Llm)?
        }
        ProviderType::OpenAiCompatible => {
            let base = acct
                .config
                .endpoint_override
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::Validation("no server URL is configured for this provider".into()))?;
            let p = OpenAiCompatProvider::new(acct.id.clone(), base, acct.keychain_ref.clone(), state.secrets.clone());
            let models = p.fetch_models().await.map_err(AppError::Llm)?;
            let ids: Vec<String> = models.iter().map(|m| m.id.clone()).collect();
            acct = llm_repo::change_config(&state.db.lock().unwrap(), account_id, |config| {
                config.server_models = ids.clone();
                config.text_only_models = models.into_iter().filter(|m| m.is_text_only).map(|m| m.id).collect();
            })?;
            ids
        }
        ProviderType::XaiOAuth => {
            let p = XaiOAuthProvider::new(
                acct.id.clone(),
                acct.keychain_ref.clone().unwrap_or_else(|| format!("provider:{}", acct.id)),
                acct.config.endpoint_override.clone(),
                state.secrets.clone(),
            );
            p.fetch_model_ids().await.map_err(AppError::Llm)?
        }
        _ => Vec::new(),
    };
    if !remote.is_empty() {
        state.remote_models.lock().unwrap().insert(acct.id.clone(), remote.clone());
    }
    Ok(catalog::models_of(&acct, &remote))
}

#[tauri::command]
pub async fn llm_refresh_provider_models(
    state: State<'_, AppState>,
    account_id: String,
) -> AppResult<Vec<ModelInfo>> {
    refresh_provider_models_inner(&state, &account_id).await
}

#[tauri::command]
pub async fn llm_connect_openai_compatible(
    state: State<'_, AppState>,
    label: Option<String>,
    base_url: String,
    api_key: Option<String>,
    models: Option<Vec<String>>,
) -> AppResult<ProviderAccountView> {
    connect_openai_compatible(&state, label, base_url, api_key, models).await
}

pub(crate) async fn connect_openai_compatible(
    state: &AppState,
    label: Option<String>,
    base_url: String,
    api_key: Option<String>,
    models: Option<Vec<String>>,
) -> AppResult<ProviderAccountView> {
    let base = base_url.trim();
    if !(base.starts_with("http://") || base.starts_with("https://")) {
        return Err(AppError::Validation(
            "server URL must start with http:// or https://".into(),
        ));
    }
    if reqwest::Url::parse(base).is_err() {
        return Err(AppError::Validation(
            "This is not a complete server address. Example: http://127.0.0.1:8080/v1".into(),
        ));
    }
    let id = "openai_compatible".to_string();
    let keychain_ref = format!("provider:{id}");
    if let Some(k) = api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        state.secrets.store(&keychain_ref, k)?;
    }
    let has_key = state
        .secrets
        .load(&keychain_ref)
        .unwrap_or(None)
        .is_some_and(|k| !k.trim().is_empty());

    let existing = {
        let db = state.db.lock().unwrap();
        llm_repo::get_provider_account(&db, &id)?
    };
    let mut cfg = existing.as_ref().map(|a| a.config.clone()).unwrap_or_default();
    if cfg.endpoint_override.as_deref() != Some(base) {
        cfg.server_models.clear();
        cfg.text_only_models.clear();
        state.remote_models.lock().unwrap().remove(&id);
    }
    cfg.endpoint_override = Some(base.to_string());
    for m in models.unwrap_or_default() {
        let t = m.trim();
        if !t.is_empty() && t.len() <= 120 && !cfg.custom_models.iter().any(|x| x == t) {
            cfg.custom_models.push(t.to_string());
        }
    }

    let acct = ProviderAccount {
        id: id.clone(),
        provider_type: ProviderType::OpenAiCompatible,
        label: label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Custom / local server")
            .to_string(),
        keychain_ref: has_key.then(|| keychain_ref.clone()),
        billing_lane: BillingLane::Api,
        status: "disconnected".into(),
        last_verified_at: existing.as_ref().and_then(|a| a.last_verified_at.clone()),
        last_error: None,
        config: cfg,
    };
    {
        let db = state.db.lock().unwrap();
        llm_repo::upsert_provider_account(&db, &acct)?;
    }
    sync_router_from_db(state)?;
    let status = state
        .llm_router
        .health_check_account(&id)
        .await
        .unwrap_or_else(|e| ProviderStatus {
            health: ProviderHealth::Error,
            message: e.message,
            checked_at: now_rfc3339(),
            details: None,
        });
    let updated = {
        let db = state.db.lock().unwrap();
        let st = health_status_str(status.health);
        let verified = (status.health == ProviderHealth::Connected).then(|| status.checked_at.clone());
        let err = (status.health != ProviderHealth::Connected).then(|| status.message.clone());
        llm_repo::update_provider_status(&db, &id, st, verified.as_deref(), err.as_deref())?;
        llm_repo::get_provider_account(&db, &id)?
            .ok_or_else(|| AppError::Other("provider disappeared".into()))?
    };
    Ok(to_account_view(state, updated, &[]))
}
