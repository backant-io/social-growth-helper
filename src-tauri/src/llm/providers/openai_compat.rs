use super::super::{
    classify_reqwest_error, LlmError, LlmErrorKind, LlmProvider, LlmRawResponse, LlmRequest,
    ProviderCapabilities, ProviderHealth, ProviderStatus, ProviderType,
};
use super::xai_oauth::{build_openai_chat_payload, parse_openai_chat_response};
use crate::secrets::SecretsService;
use crate::util::now_rfc3339;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn normalize_base_url(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_string()
}

pub struct OpenAiCompatProvider {
    account_id: String,
    base_url: String,
    keychain_ref: Option<String>,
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
            .timeout(Duration::from_secs(300))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            account_id: account_id.into(),
            base_url: normalize_base_url(&base_url.into()),
            keychain_ref,
            secrets,
            client,
        }
    }

    fn base(&self) -> Result<&str, LlmError> {
        if self.base_url.is_empty() {
            return Err(LlmError::new(
                LlmErrorKind::InvalidConfig,
                "No server URL is configured for this provider. Reconnect it with a URL.",
            ));
        }
        Ok(&self.base_url)
    }

    fn auth(&self, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let Some(kref) = self.keychain_ref.as_deref().filter(|k| !k.trim().is_empty()) else {
            return rb;
        };
        match self.secrets.load(kref) {
            Ok(Some(k)) if !k.trim().is_empty() => rb.bearer_auth(k),
            _ => rb,
        }
    }

    pub async fn fetch_model_ids(&self) -> Result<Vec<String>, LlmError> {
        let base = self.base()?;
        let res = self
            .auth(self.client.get(format!("{base}/models")).timeout(Duration::from_secs(15)))
            .send()
            .await
            .map_err(|e| classify_reqwest_error(base, &e))?;
        if !res.status().is_success() {
            return Err(LlmError::new(
                LlmErrorKind::ProviderDown,
                format!("{base}/models returned HTTP {}", res.status()),
            ));
        }
        let v: Value = res
            .json()
            .await
            .map_err(|e| LlmError::new(LlmErrorKind::ProviderDown, e.to_string()))?;
        let ids = v["data"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m["id"].as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Ok(ids)
    }
}

fn server_answers(status: reqwest::StatusCode) -> bool {
    status.is_success() || status.as_u16() == 404 || status.as_u16() == 405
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
            vision: false,
            json_schema: true,
            streaming: false,
            thinking: false,
        }
    }

    async fn health_check(&self) -> Result<ProviderStatus, LlmError> {
        let checked_at = now_rfc3339();
        let base = match self.base() {
            Ok(b) => b,
            Err(e) => {
                return Ok(ProviderStatus {
                    health: ProviderHealth::Disconnected,
                    message: e.message,
                    checked_at,
                    details: None,
                })
            }
        };
        match self
            .auth(self.client.get(format!("{base}/models")).timeout(Duration::from_secs(15)))
            .send()
            .await
        {
            Ok(res) if res.status().as_u16() == 401 || res.status().as_u16() == 403 => Ok(ProviderStatus {
                health: ProviderHealth::Expired,
                message: "The server rejected the API key (HTTP 401/403).".into(),
                checked_at,
                details: None,
            }),
            Ok(res) if server_answers(res.status()) => {
                Ok(ProviderStatus {
                    health: ProviderHealth::Connected,
                    message: format!("Server reachable at {base}"),
                    checked_at,
                    details: None,
                })
            }
            Ok(res) => Ok(ProviderStatus {
                health: ProviderHealth::Error,
                message: format!("{base} returned HTTP {}", res.status()),
                checked_at,
                details: None,
            }),
            Err(e) => {
                let err = classify_reqwest_error(base, &e);
                Ok(ProviderStatus {
                    health: if err.kind == LlmErrorKind::Offline {
                        ProviderHealth::Offline
                    } else {
                        ProviderHealth::Error
                    },
                    message: err.message,
                    checked_at,
                    details: None,
                })
            }
        }
    }

    async fn complete(&self, req: &LlmRequest) -> Result<LlmRawResponse, LlmError> {
        let base = self.base()?;
        let payload = build_openai_chat_payload(req);
        let t0 = Instant::now();

        let res = self
            .auth(self.client.post(format!("{base}/chat/completions")))
            .json(&payload)
            .send()
            .await
            .map_err(|e| classify_reqwest_error(base, &e))?;

        let status = res.status();
        let body: Value = res.json().await.map_err(|e| {
            LlmError::new(LlmErrorKind::ProviderDown, format!("bad JSON from {base}: {e}"))
        })?;

        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(LlmError::new(
                LlmErrorKind::AuthExpired,
                "The server rejected the API key (HTTP 401/403).",
            ));
        }
        if status.as_u16() == 429 {
            return Err(LlmError::new(
                LlmErrorKind::RateLimited,
                "The server rate limit was reached (429).",
            ));
        }
        if !status.is_success() {
            return Err(LlmError::new(
                LlmErrorKind::ProviderDown,
                format!("{base} HTTP {status}: {body}"),
            ));
        }

        parse_openai_chat_response(&body, t0.elapsed().as_millis() as u64)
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