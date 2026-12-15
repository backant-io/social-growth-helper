use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct DistroSteps {
    pub name: String,
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SetupGuide {
    pub title: String,
    pub summary: String,
    pub no_file_fallback: bool,
    pub options: Vec<DistroSteps>,
    pub verify: String,
}

/// Historical Linux Secret Service steps (kept for serde/API shape).
///
/// Secrets now live in local app data on every platform, so Settings no longer surfaces this
/// guide. See `docs/linux-secret-service.md`.
pub fn linux_setup_guide() -> SetupGuide {
    SetupGuide {
        title: "API keys use local app data".into(),
        summary: "Social Growth Helper stores API keys and OAuth tokens in the app data directory \
                  (not Keychain / Secret Service), so Mac ACL prompts and missing libsecret no longer block the app."
            .into(),
        no_file_fallback: false,
        options: vec![],
        verify: "Open Settings → Security. Status should show local app data as ready.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_documents_app_data() {
        let g = linux_setup_guide();
        assert!(!g.no_file_fallback);
        assert!(g.summary.to_lowercase().contains("app data"));
    }
}
