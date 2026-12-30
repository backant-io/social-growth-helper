use crate::local_x::LocalX;
use regex::Regex;
use serde_json::{json, Value};
use social_growth_helper_lib::completion::{Completion, CompletionError, CompletionProvider, CompletionRequest, TaskSlot};
use std::sync::Arc;
use std::time::Duration;

pub struct Model {
    pub x: Arc<LocalX>,
}

impl Model {
    async fn seen(&self, post_id: &str, ready: impl Fn(&Value) -> bool) -> Value {
        let mut clock = tokio::time::interval(Duration::from_millis(50));
        let mut last = Value::Null;
        for _ in 0..400 {
            clock.tick().await;
            let eyes = self.x.state().await["eyes"].as_object().and_then(|all| all.iter().find(|(path, _)| path.ends_with(post_id)).map(|(_, e)| e.clone()));
            last = eyes.unwrap_or(Value::Null);
            if ready(&last) {
                break;
            }
        }
        last
    }

    async fn point(&self, prompt: &str) -> Value {
        let part = |pattern: &str| Regex::new(pattern).expect("a pattern").captures(prompt).map(|c| c[1].to_string()).unwrap_or_default();
        let (mut post_id, approved) = (part(r"/ status (\d+)"), part(r"never invent text\): (.+)"));
        if prompt.contains("This is a new post") {
            post_id = "/compose/post".into();
        }
        if post_id.is_empty() {
            return json!({ "action": "give_up", "reason": "not visible" });
        }
        if prompt.contains("See the window") || prompt.contains("See the open quote window") {
            let eyes = self.seen(&post_id, |e| e["seen"]["focused"] == true).await;
            return if eyes["seen"]["focused"] == true { json!({ "action": "composer_ready" }) } else { json!({ "action": "give_up", "reason": "no window" }) };
        }
        if prompt.contains("Click Reply if needed") {
            let eyes = self.seen(&post_id, |e| e["seen"]["box"].is_object()).await;
            return if eyes["seen"]["focused"] == true { json!({ "action": "composer_ready" }) } else { json!({ "action": "click", "x": eyes["seen"]["box"]["x"], "y": eyes["seen"]["box"]["y"] }) };
        }
        if prompt.contains("Confirm that exact text") {
            let eyes = self.seen(&post_id, |e| e["seen"]["text"] == approved.as_str()).await;
            return if eyes["seen"]["text"] == approved.as_str() { json!({ "action": "text_ok" }) } else { json!({ "action": "give_up", "reason": "the text is different" }) };
        }
        let media: u64 = part(r"its (\d+) media files").parse().unwrap_or(0);
        let ready = |e: &Value| e["seen"]["ready"] == true && e["seen"]["media"].as_u64() == Some(media);
        let eyes = self.seen(&post_id, ready).await;
        if !ready(&eyes) {
            return json!({ "action": "give_up", "reason": "the button is grey" });
        }
        json!({ "action": "submit", "x": eyes["seen"]["send"]["x"], "y": eyes["seen"]["send"]["y"] })
    }
}

#[async_trait::async_trait]
impl CompletionProvider for Model {
    fn is_configured(&self, _: TaskSlot) -> bool {
        true
    }

    async fn complete(&self, req: CompletionRequest) -> Result<Completion, CompletionError> {
        let answer = match req.task {
            TaskSlot::PostScoring => {
                let id = Regex::new(r#""id": "(\d+)""#).expect("a pattern");
                let scores: Vec<Value> = id.captures_iter(&req.user).map(|c| json!({ "id": c[1], "score": 91, "angle": "Answer the question", "reasoning": "It asks for an answer" })).collect();
                json!({ "scores": scores })
            }
            TaskSlot::ReplyDrafting => json!({ "variants": [{ "tone": "direct", "text": "We removed the queue and kept one table. Support mail went down by half." }] }),
            TaskSlot::BrowserNavigation => self.point(&req.system).await,
        };
        Ok(Completion { text: answer.to_string(), model: "local-test-model".into() })
    }
}
