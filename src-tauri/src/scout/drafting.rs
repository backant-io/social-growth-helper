use super::repo::complete_post_text;
use super::scoring::ModelUse;
use super::session::ScoutEnv;
use super::views::read_status_page;
use crate::completion::TaskSlot;
use crate::drafts::edit::DEFAULT_MAX_CHARS;
use crate::drafts::generate::{self as draft_gen, GenRequest, Instruction, StyleContext};
use crate::drafts::repo::{self as draft_repo, DraftView};
use crate::error::AppResult;
use crate::selectors;

pub(super) struct QueuedPost {
    pub evaluation_id: String,
    pub angle: String,
    pub reasoning: String,
    pub is_cut_off: bool,
    pub image: Option<String>,
}

struct Prepared {
    view: DraftView,
    style: StyleContext,
    context: Option<String>,
}

fn open_empty_draft(env: &ScoutEnv<'_>, evaluation_id: &str) -> AppResult<Option<DraftView>> {
    let db = env.db.lock().unwrap();
    let draft_id = draft_repo::create_for_evaluation(&db, env.profile_id, evaluation_id)?;
    let view = draft_repo::get_view(&db, &draft_id)?;
    Ok((view.edited_text.trim().is_empty() && view.variants.is_empty()).then_some(view))
}

fn prepare(env: &ScoutEnv<'_>, mut view: DraftView, full_text: Option<String>) -> AppResult<Prepared> {
    let db = env.db.lock().unwrap();
    if let Some(text) = full_text {
        complete_post_text(&db, &view.post.observed_id, &text)?;
        view.post.text = text;
    }
    let style = draft_repo::load_style_for_generation(&db, env.profile_id, &view.post.text)?;
    let context = draft_repo::post_context(&db, &view.post.observed_id)?;
    Ok(Prepared { view, style, context })
}

async fn read_full_text(env: &ScoutEnv<'_>, session_id: &str, view: &DraftView) -> Option<String> {
    let id = &view.post.platform_post_id;
    match read_status_page(env.browser, &view.post.handle, id, selectors::post_page_js(id)).await {
        Ok(page) => {
            let shown = view.post.text.chars().count();
            page["tweetText"].as_str().map(str::trim).filter(|t| t.chars().count() > shown).map(str::to_string)
        }
        Err(e) => {
            log::info!("scout {session_id}: the full text of {id} was not read: {e}");
            None
        }
    }
}

async fn draft_one(env: &ScoutEnv<'_>, session_id: &str, post: &QueuedPost, view: DraftView) -> Option<AppResult<()>> {
    let can_open_pages = env.reply_reads > 0;
    let full_text = if post.is_cut_off && can_open_pages { env.cancellable(read_full_text(env, session_id, &view)).await? } else { None };
    let Prepared { view, style, context } = match prepare(env, view, full_text) {
        Ok(prepared) => prepared,
        Err(e) => return Some(Err(e)),
    };
    let req = GenRequest {
        quote: view.kind == "quote",
        handle: &view.post.handle,
        post_text: &view.post.text,
        max_chars: DEFAULT_MAX_CHARS,
        style: &style,
        instruction: Instruction::Fresh,
        current: None,
        angle: Some(post.angle.as_str()),
        model_hint: None,
        context: context.as_deref(),
        why_working: Some(post.reasoning.as_str()),
        media: &view.post.media,
        image: post.image.as_deref(),
    };
    match env.cancellable(draft_gen::generate(&*env.completion, &req)).await? {
        Ok(gen) => {
            let db = env.db.lock().unwrap();
            Some(draft_repo::add_variants(&db, &view.id, &gen.variants, &gen.model).map(|_| ()))
        }
        Err(e) => {
            log::warn!("scout {session_id}: no draft for {}: {e}", view.post.platform_post_id);
            Some(Ok(()))
        }
    }
}

pub(super) async fn draft_queued(env: &ScoutEnv<'_>, session_id: &str, posts: &[QueuedPost], usage: &mut ModelUse) {
    for post in posts {
        if env.should_stop() || !env.completion.is_configured(TaskSlot::ReplyDrafting) {
            return;
        }
        if let Some(problem) = env.completion.problem(TaskSlot::ReplyDrafting) {
            usage.failed(env, session_id, &problem.message);
            return;
        }
        let drafted = match open_empty_draft(env, &post.evaluation_id) {
            Ok(None) => continue,
            Ok(Some(view)) => match draft_one(env, session_id, post, view).await {
                Some(drafted) => drafted,
                None => return,
            },
            Err(e) => Err(e),
        };
        if let Err(e) = drafted {
            log::warn!("scout {session_id}: the draft of {} was not stored: {e}", post.evaluation_id);
        }
    }
}
