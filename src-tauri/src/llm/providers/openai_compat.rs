use super::super::{
    classify_reqwest_error, kind_of_http_failure, LlmError, LlmErrorKind, LlmProvider, LlmRawResponse, LlmRequest,
    ProviderCapabilities, ProviderHealth, ProviderStatus, ProviderType,
};
use super::xai_oauth::{build_openai_chat_payload, parse_openai_chat_response};
use crate::secrets::SecretsService;
use crate::util::now_rfc3339;
use async_trait::async_trait;
use reqwest::{Client, RequestBuilder};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

const NO_PICTURES: [&str; 10] = [
    "image input is not supported",
    "image inputs are not supported",
    "images are not supported",
    "not support image",
    "not support vision",
    "not a multimodal model",
    "at most 0 image",
    "that support image input",
    "missing data required for image input",
    "unknown variant `image_url`",
];

pub fn normalize_base_url(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_string()
}

fn without_login(address: &str) -> String {
    let Ok(mut url) = reqwest::Url::parse(address) else { return address.to_string() };
    match (url.set_username(""), url.set_password(None)) {
        (Ok(()), Ok(())) => normalize_base_url(url.as_str()),
        _ => address.to_string(),
    }
}

pub struct ServerModel {
    pub id: String,
    pub is_text_only: bool,
}

fn server_model(raw: &Value) -> Option<ServerModel> {
    let id = raw["id"].as_str().map(str::trim).filter(|id| !id.is_empty())?;
    let kinds = raw["architecture"]["input_modalities"].as_array();
    let is_text_only = raw["capabilities"]["vision"] == false || kinds.is_some_and(|kinds| !kinds.iter().any(|kind| kind == "image"));
    Some(ServerModel { id: id.to_string(), is_text_only })
}

pub struct OpenAiCompatProvider {
    account_id: String,
    address: String,
    shown_address: String,
    keychain_ref: Option<String>,
    has_typed_models: bool,
    secrets: Arc<SecretsService>,
    client: Client,
}

impl OpenAiCompatProvider {
    pub fn new(
        account_id: impl Into<String>,
        base_url: impl Into<String>,
        keychain_ref: Option<String>,
        secrets: Arc<SecretsService>,
    ) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(300))
            .build()
            .unwrap_or_else(|_| Client::new());
        let address = normalize_base_url(&base_url.into());
        Self {
            account_id: account_id.into(),
            shown_address: without_login(&address),
            address,
            keychain_ref,
            has_typed_models: false,
            secrets,
            client,
        }
    }

    pub fn with_typed_models(self, typed: &[String]) -> Self {
        Self { has_typed_models: !typed.is_empty(), ..self }
    }

    fn base(&self) -> Result<&str, LlmError> {
        if self.shown_address.is_empty() {
            return Err(LlmError::new(
                LlmErrorKind::InvalidConfig,
                "No server URL is configured for this provider. Reconnect it with a URL.",
            ));
        }
        Ok(&self.shown_address)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.address)
    }

    fn auth(&self, rb: RequestBuilder) -> RequestBuilder {
        let Some(kref) = self.keychain_ref.as_deref().filter(|k| !k.trim().is_empty()) else {
            return rb;
        };
        match self.secrets.load(kref) {
            Ok(Some(k)) if !k.trim().is_empty() => rb.bearer_auth(k),
            _ => rb,
        }
    }

    async fn ask(&self, base: &str, request: RequestBuilder) -> Result<(u16, String), LlmError> {
        let res = self.auth(request).send().await.map_err(|e| no_answer(base, &e))?;
        let status = res.status().as_u16();
        let text = res.text().await.map_err(|e| no_answer(base, &e))?;
        Ok((status, text))
    }

    async fn model_list(&self, base: &str) -> Result<Option<Vec<ServerModel>>, LlmError> {
        let (status, text) = self.ask(base, self.client.get(self.url("/models")).timeout(Duration::from_secs(15))).await?;
        if has_no_such_path(status) {
            return Ok(None);
        }
        if !is_success(status) {
            return Err(refusal(base, status, &text));
        }
        let body = serde_json::from_str::<Value>(&text).ok().filter(|body| body["error"].is_null()).ok_or_else(|| wrong_address(base))?;
        let list = body.as_array().or_else(|| body["data"].as_array());
        let has_list = list.is_some() || body["object"] == "list";
        Ok(has_list.then(|| list.into_iter().flatten().filter_map(server_model).collect()))
    }

    pub async fn fetch_models(&self) -> Result<Vec<ServerModel>, LlmError> {
        let base = self.base()?;
        let models = self.model_list(base).await?.unwrap_or_default();
        if models.is_empty() {
            return Err(no_models(base));
        }
        Ok(models)
    }

    async fn check(&self) -> Result<String, LlmError> {
        let base = self.base()?;
        let list = self.model_list(base).await?;
        let empty_question = self.client.post(self.url("/chat/completions")).timeout(Duration::from_secs(5)).json(&json!({}));
        let answer = self.ask(base, empty_question).await;
        match answer {
            Ok((status @ (401 | 403), text)) => return Err(refusal(base, status, &text)),
            Ok((status, text)) if list.is_none() && has_no_such_path(status) && !is_about_a_model(&text) => return Err(wrong_address(base)),
            Err(e) if list.is_none() => return Err(e),
            Ok(_) | Err(_) => {}
        }
        if list.unwrap_or_default().is_empty() && !self.has_typed_models {
            return Err(no_models(base));
        }
        Ok(format!("Server reachable at {base}"))
    }
}

fn is_success(status: u16) -> bool {
    (200..300).contains(&status)
}

fn has_no_such_path(status: u16) -> bool {
    matches!(status, 404 | 405)
}

fn is_about_a_model(refusal: &str) -> bool {
    !refusal.trim_start().starts_with('<') && refusal.to_lowercase().contains("model")
}

fn wrong_address(base: &str) -> LlmError {
    LlmError::new(
        LlmErrorKind::InvalidConfig,
        format!("There is no OpenAI-compatible API at {base}. Correct the address. It usually ends with /v1."),
    )
}

fn no_models(base: &str) -> LlmError {
    LlmError::new(
        LlmErrorKind::InvalidConfig,
        format!("The server at {base} shows no models. Load a model on the server, or type the model IDs."),
    )
}

fn no_answer(base: &str, error: &reqwest::Error) -> LlmError {
    let found = classify_reqwest_error(base, error);
    match found.kind {
        LlmErrorKind::Offline => LlmError::new(found.kind, format!("No server answers at {base}. Start the server, or correct the address.")),
        _ => found,
    }
}

fn refusal(base: &str, status: u16, detail: &str) -> LlmError {
    let lower = detail.to_lowercase();
    let detail: String = detail.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
    match status {
        401 | 403 => LlmError::new(LlmErrorKind::AuthExpired, format!("The server at {base} did not accept the API key (HTTP {status}). Enter the correct key.")),
        429 => LlmError::new(LlmErrorKind::RateLimited, "The server rate limit was reached (429)."),
        _ if NO_PICTURES.iter().any(|sign| lower.contains(sign)) => {
            LlmError::new(LlmErrorKind::UnsupportedCapability, format!("The model on {base} cannot see pictures: {detail}"))
        }
        _ => LlmError::new(kind_of_http_failure(status, &lower), format!("{base} returned HTTP {status}: {detail}")),
    }
}

fn health_of(kind: LlmErrorKind) -> ProviderHealth {
    match kind {
        LlmErrorKind::AuthExpired => ProviderHealth::Expired,
        LlmErrorKind::Offline => ProviderHealth::Offline,
        LlmErrorKind::InvalidConfig => ProviderHealth::Disconnected,
        _ => ProviderHealth::Error,
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompatProvider {
    fn account_id(&self) -> &str {
        &self.account_id
    }

    fn provider_type(&self) -> ProviderType {
        ProviderType::OpenAiCompatible
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            vision: true,
            json_schema: true,
            streaming: false,
            thinking: false,
        }
    }

    async fn health_check(&self) -> Result<ProviderStatus, LlmError> {
        let (health, message) = match self.check().await {
            Ok(message) => (ProviderHealth::Connected, message),
            Err(e) => (health_of(e.kind), e.message),
        };
        Ok(ProviderStatus { health, message, checked_at: now_rfc3339(), details: None })
    }

    async fn complete(&self, req: &LlmRequest) -> Result<LlmRawResponse, LlmError> {
        let base = self.base()?;
        let payload = build_openai_chat_payload(req);
        let t0 = Instant::now();
        let (status, text) = self.ask(base, self.client.post(self.url("/chat/completions")).json(&payload)).await?;
        if !is_success(status) {
            return Err(refusal(base, status, &text));
        }
        let body: Value = serde_json::from_str(&text)
            .map_err(|e| LlmError::new(LlmErrorKind::ProviderDown, format!("bad JSON from {base}: {e}")))?;
        let answer = parse_openai_chat_response(&body, t0.elapsed().as_millis() as u64)?;
        if answer.text.trim().is_empty() {
            return Err(LlmError::new(LlmErrorKind::ProviderDown, format!("The server at {base} gave an empty answer.")));
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{LlmMessage, TaskType};
    use crate::secrets::{MemoryBackend, Platform};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn serve_once(response: &'static str) -> (String, std::sync::mpsc::Receiver<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = vec![0u8; 65536];
            let n = stream.read(&mut buf).unwrap();
            let raw = String::from_utf8_lossy(&buf[..n]).to_string();
            let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw.as_str(), ""));
            let request_line = head.lines().next().unwrap_or_default().to_string();
            let auth = head
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                .unwrap_or_default()
                .to_string();
            tx.send((format!("{request_line}|{auth}"), body.to_string())).unwrap();
            stream
                .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{response}", response.len()).as_bytes())
                .unwrap();
        });
        (format!("http://{addr}/v1"), rx)
    }

    fn test_secrets() -> Arc<SecretsService> {
        Arc::new(SecretsService::with_backend(Box::new(MemoryBackend::new()), Platform::Macos, true))
    }

    fn req() -> LlmRequest {
        LlmRequest {
            task_type: TaskType::PostScoring,
            model_id: "qwen4".into(),
            system_prompt: Some("score it".into()),
            messages: vec![LlmMessage::user_text("a post")],
            temperature: None,
            reasoning_effort: None,
            max_tokens: None,
            json_schema: None,
            prompt_version: None,
        }
    }

    #[tokio::test]
    async fn posts_an_openai_chat_request_and_parses_the_reply() {
        let body = r#"{"choices":[{"message":{"content":"{\"scores\":[]}"}}],"usage":{"prompt_tokens":10,"completion_tokens":5}}"#;
        let (base, rx) = serve_once(body);
        let p = OpenAiCompatProvider::new("acc", format!("{base}/"), None, test_secrets());
        let res = p.complete(&req()).await.unwrap();
        assert!(res.text.contains("scores"));
        assert_eq!(res.usage.input_tokens, 10);
        let (line_auth, sent_body) = rx.recv().unwrap();
        assert!(line_auth.starts_with("POST /v1/chat/completions"), "{line_auth}");
        assert!(!line_auth.contains("Bearer"), "no key stored means no auth header");
        let v: Value = serde_json::from_str(&sent_body).unwrap();
        assert_eq!(v["model"], "qwen4");
    }

    #[tokio::test]
    async fn sends_the_bearer_token_when_a_key_is_stored() {
        let body = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
        let (base, rx) = serve_once(body);
        let secrets = test_secrets();
        secrets.store("provider:acc", "sk-local").unwrap();
        let p = OpenAiCompatProvider::new("acc", &base, Some("provider:acc".into()), secrets);
        p.complete(&req()).await.unwrap();
        let (line_auth, _) = rx.recv().unwrap();
        assert!(line_auth.contains("Bearer sk-local"), "{line_auth}");
    }

    #[tokio::test]
    async fn a_login_in_the_address_goes_to_the_server_and_never_into_a_message() {
        let (base, rx) = serve_once(r#"{"choices":[{"message":{"content":""}}]}"#);
        let address = base.replace("http://", "http://user:hunter-pass@");
        let p = OpenAiCompatProvider::new("acc", address, None, test_secrets());
        let refused = p.complete(&req()).await.unwrap_err().message;
        assert_eq!(refused, format!("The server at {base} gave an empty answer."));
        let (line_auth, _) = rx.recv().unwrap();
        assert!(line_auth.contains("Basic dXNlcjpodW50ZXItcGFzcw=="), "{line_auth}");
    }

    #[tokio::test]
    async fn missing_base_url_fails_as_invalid_config() {
        let p = OpenAiCompatProvider::new("acc", "  ", None, test_secrets());
        let err = p.complete(&req()).await.unwrap_err();
        assert_eq!(err.kind, LlmErrorKind::InvalidConfig);
    }

    #[test]
    fn normalizes_trailing_slashes() {
        assert_eq!(normalize_base_url(" http://127.0.0.1:18080/v1// "), "http://127.0.0.1:18080/v1");
    }
}
