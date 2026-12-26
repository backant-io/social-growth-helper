use crate::error::{AppError, AppResult};
use rusqlite::Connection;

pub fn close_open_replies(conn: &Connection, evaluation_or_post_id: &str) -> AppResult<()> {
    let goes_out: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM reply_drafts WHERE ?1 IN (evaluation_id, observed_post_id) AND status IN ('queued_for_publish', 'publishing'))",
        [evaluation_or_post_id],
        |r| r.get(0),
    )?;
    if goes_out {
        return Err(AppError::Validation("Your reply to this post goes out now.".into()));
    }
    conn.execute(
        "UPDATE reply_drafts SET status = 'discarded' WHERE ?1 IN (evaluation_id, observed_post_id) AND status IN ('draft', 'failed')",
        [evaluation_or_post_id],
    )?;
    Ok(())
}
