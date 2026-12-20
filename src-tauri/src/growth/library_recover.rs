use super::library::SearchHit;
use crate::error::AppResult;
use rusqlite::{params, Connection};

fn norm(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
}

fn same_post(saved: &str, found: &str) -> bool {
    let a = norm(saved);
    let b = norm(found);
    if a.len() < 24 || b.len() < 24 {
        return !a.is_empty() && a == b;
    }
    a == b || a.starts_with(&b) || b.starts_with(&a) || a.contains(&b) || b.contains(&a)
}

fn rewrite(conn: &Connection, profile_id: &str, row_id: &str, post_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE viral_library_items SET post_id = ?1 WHERE profile_id = ?2 AND id = ?3",
        params![post_id, profile_id, row_id],
    )?;
    Ok(())
}

fn already_saved(conn: &Connection, profile_id: &str, post_id: &str, row_id: &str) -> AppResult<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM viral_library_items WHERE profile_id = ?1 AND post_id = ?2 AND id != ?3",
        params![profile_id, post_id, row_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

fn synthetic_rows(conn: &Connection, profile_id: &str) -> AppResult<Vec<(String, String, String, String)>> {
    let mut st = conn.prepare("SELECT id, post_id, handle, text FROM viral_library_items WHERE profile_id = ?1")?;
    let rows = st.query_map([profile_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
    })?;
    Ok(rows.filter_map(|r| r.ok()).filter(|(_, post_id, _, _)| !crate::drafts::links::is_status_id(post_id)).collect())
}

fn observed_match(conn: &Connection, profile_id: &str, handle: &str, text: &str) -> AppResult<Option<String>> {
    let mut st = conn.prepare(
        "SELECT platform_post_id, text FROM observed_posts WHERE profile_id = ?1 AND lower(author_handle) = lower(?2)",
    )?;
    let rows = st.query_map(params![profile_id, handle], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (id, found) = row?;
        if crate::drafts::links::is_status_id(&id) && same_post(text, &found) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

pub fn heal_saved(conn: &Connection, profile_id: &str) -> AppResult<usize> {
    let mut n = 0;
    for (row_id, _, handle, text) in synthetic_rows(conn, profile_id)? {
        let Some(post_id) = observed_match(conn, profile_id, &handle, &text)? else {
            continue;
        };
        if already_saved(conn, profile_id, &post_id, &row_id)? {
            continue;
        }
        rewrite(conn, profile_id, &row_id, &post_id)?;
        n += 1;
    }
    Ok(n)
}

pub fn heal_from_hits(conn: &Connection, profile_id: &str, hits: &[SearchHit]) -> AppResult<usize> {
    let mut n = 0;
    for (row_id, _, handle, text) in synthetic_rows(conn, profile_id)? {
        let Some(hit) = hits.iter().find(|h| h.handle.eq_ignore_ascii_case(&handle) && same_post(&text, &h.text)) else {
            continue;
        };
        if !crate::drafts::links::is_status_id(&hit.post_id) || already_saved(conn, profile_id, &hit.post_id, &row_id)? {
            continue;
        }
        rewrite(conn, profile_id, &row_id, &hit.post_id)?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::repo::testutil::db;
    use crate::formats::detect::PostMetrics;
    use crate::growth::library::SearchHit;

    fn insert_saved(conn: &Connection, profile: &str, post_id: &str, text: &str) {
        conn.execute(
            "INSERT INTO viral_library_items (id, profile_id, post_id, handle, text, metrics_json, niches_json, saved_at, source_query, author_name)
             VALUES ('row-1', ?1, ?2, 'webdevcody', ?3, '{}', '[]', '2026-12-20T08:59:33Z', '@webdevcody', 'WebDevCody')",
            params![profile, post_id, text],
        )
        .unwrap();
    }

    fn insert_observed(conn: &Connection, profile: &str, post_id: &str, text: &str) {
        conn.execute(
            "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, text, feed_source, first_seen_at, metrics_at_capture_json)
             VALUES ('obs-1', ?1, ?2, 'webdevcody', ?3, 'for_you', '2026-12-20T08:00:00Z', '{}')",
            params![profile, post_id, text],
        )
        .unwrap();
    }

    #[test]
    fn recovers_a_synthetic_saved_id_from_an_observed_permalink() {
        let (conn, profile) = db();
        let text = "Every PR your agents open should include an overview, before/after screenshots.";
        insert_saved(&conn, &profile, "webdevcody-4h", text);
        insert_observed(&conn, &profile, "2134478339150651860", text);
        assert_eq!(heal_saved(&conn, &profile).unwrap(), 1);
        let id: String = conn
            .query_row("SELECT post_id FROM viral_library_items WHERE id = 'row-1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(id, "2134478339150651860");
    }

    #[test]
    fn recovers_a_synthetic_saved_id_from_a_search_hit() {
        let (conn, profile) = db();
        let text = "Every PR your agents open should include an overview, before/after screenshots.";
        insert_saved(&conn, &profile, "webdevcody-4h", text);
        let hits = [SearchHit {
            post_id: "2134478339150651860".into(),
            handle: "webdevcody".into(),
            text: text.into(),
            metrics: PostMetrics::default(),
            author_name: String::new(),
            avatar_url: None,
            posted_at: None,
            saved: false,
            already_engaged: false,
            signal: String::new(),
        }];
        assert_eq!(heal_from_hits(&conn, &profile, &hits).unwrap(), 1);
        let id: String = conn
            .query_row("SELECT post_id FROM viral_library_items WHERE id = 'row-1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(id, "2134478339150651860");
    }
}
