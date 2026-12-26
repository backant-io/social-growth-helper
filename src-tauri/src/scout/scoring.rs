use super::score::{apply_outlier_and_preferences, batch_images, build_scoring_prompt, heuristic_score, image_note, parse_scores, scoring_slots, Candidate, Score};
use super::session::{record_activity, ScoutEnv};
use crate::completion::{CompletionRequest, TaskSlot};
use crate::storage::repo::Preferences;

const NO_ANSWER: &str = "The AI model does not answer.";
const NO_SCORES: &str = "The AI model answers without scores.";
const HEURISTIC: &str = "heuristic";

pub(super) struct ModelUse {
    pub heuristic_scored: i64,
    pub model: String,
    pub problem: Option<String>,
}

impl Default for ModelUse {
    fn default() -> Self {
        Self { heuristic_scored: 0, model: HEURISTIC.into(), problem: None }
    }
}

impl ModelUse {
    pub fn failed(&mut self, env: &ScoutEnv<'_>, session_id: &str, message: &str) {
        if self.problem.is_none() {
            log::warn!("scout {session_id}: {message}");
            record_activity(env, "error", "Scout continues without AI", Some(message), Some(false));
        }
        self.problem = Some(message.to_string());
    }
}

async fn ask_model(env: &ScoutEnv<'_>, session_id: &str, rubric: &str, batch: &[Candidate], usage: &mut ModelUse) -> Option<Vec<Score>> {
    if !env.completion.is_configured(TaskSlot::PostScoring) {
        return Some(vec![]);
    }
    if let Some(problem) = env.completion.problem(TaskSlot::PostScoring) {
        usage.failed(env, session_id, &problem.message);
        return Some(vec![]);
    }
    let ids: Vec<String> = batch.iter().filter_map(|c| c.post.id.clone()).collect();
    let (system, user) = build_scoring_prompt(rubric, batch);
    let req = CompletionRequest::new(TaskSlot::PostScoring, system, user, true).with_slots(scoring_slots(rubric, batch)).with_images(batch_images(batch)).with_image_note(image_note(batch));
    match env.cancellable(env.completion.complete(req)).await? {
        Ok(c) => {
            let scores = parse_scores(&c.text, &ids);
            if scores.is_empty() {
                usage.failed(env, session_id, NO_SCORES);
            } else {
                usage.problem = None;
                usage.model = c.model;
            }
            Some(scores)
        }
        Err(e) => {
            log::warn!("scout {session_id}: scoring failed: {e}");
            let problem = env.completion.problem(TaskSlot::PostScoring).map_or_else(|| NO_ANSWER.to_string(), |p| p.message);
            usage.failed(env, session_id, &problem);
            Some(vec![])
        }
    }
}

pub(super) async fn score_batch(
    env: &ScoutEnv<'_>,
    session_id: &str,
    rubric: &str,
    batch: &[Candidate],
    prefs: &Preferences,
    usage: &mut ModelUse,
) -> Option<Vec<(Candidate, Score, String)>> {
    if env.should_stop() {
        return None;
    }
    let by_model = ask_model(env, session_id, rubric, batch, usage).await?;
    if env.should_stop() {
        return None;
    }
    let mut out = vec![];
    for c in batch {
        let scored = by_model.iter().find(|s| Some(s.id.as_str()) == c.post.id.as_deref()).cloned();
        let (score, model) = match scored {
            Some(s) => (s, usage.model.clone()),
            None => {
                usage.heuristic_scored += 1;
                (heuristic_score(c, prefs), HEURISTIC.to_string())
            }
        };
        out.push((c.clone(), apply_outlier_and_preferences(score, c, prefs), model));
    }
    Some(out)
}
