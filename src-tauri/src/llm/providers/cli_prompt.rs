pub fn never_an_option(prompt: String) -> String {
    if prompt.starts_with('-') {
        format!("\n{prompt}")
    } else {
        prompt
    }
}

#[cfg(test)]
mod tests {
    use crate::llm::providers::claude_cli::build_cli_args;
    use crate::llm::{LlmMessage, LlmRequest, TaskType};

    #[test]
    fn a_prompt_that_starts_with_a_dash_is_not_an_option_of_the_cli() {
        let first_argument = |prompt: &str| {
            let req = LlmRequest {
                task_type: TaskType::ReplyDrafting,
                model_id: "sonnet".into(),
                system_prompt: None,
                messages: vec![LlmMessage::user_text(prompt)],
                temperature: None,
                reasoning_effort: None,
                max_tokens: None,
                json_schema: None,
                prompt_version: None,
            };
            build_cli_args(&req, false).remove(1)
        };
        assert_eq!(first_argument("--mcp-config=other.json"), "\n--mcp-config=other.json");
        assert_eq!(first_argument("- one rule"), "\n- one rule");
        assert_eq!(first_argument("Write one answer"), "Write one answer");
    }
}
