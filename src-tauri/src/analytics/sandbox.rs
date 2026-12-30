//! Sandboxed read-only SQL compiler & executor for declarative widget specs (ANL-20).
//!
//! Guarantees:
//! - Only allowlisted `v_analytics_*` views can be queried.
//! - Every identifier is checked against the view's explicit column allowlist (never interpolated untrusted SQL).
//! - Always scopes by `profile_id` and `window_days` (<= 365).
//! - Executes under `PRAGMA query_only = ON` so SQLite rejects any mutation even in theory.

use super::spec::{validate_spec, AllowedView, FilterOp, SortDir, WidgetSort, WidgetSpec, DEFAULT_WINDOW_DAYS, MAX_WINDOW_DAYS};
use super::schedule::now_unix_secs;
use super::views::view_time_column;
use crate::error::{AppError, AppResult};
use crate::util::format_unix;
use rusqlite::{params, types::Value as SqlValue, types::ValueRef, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WidgetQueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<BTreeMap<String, serde_json::Value>>,
    pub row_count: usize,
    pub total_rows: u32,
    pub window_days: u32,
    pub covers: Option<CoveredDays>,
    pub executed_view: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoveredDays {
    pub since: Option<String>,
    pub until: String,
}

/// RAII guard that enforces `PRAGMA query_only = ON` for the duration of a widget read.
struct QueryOnlyGuard<'a> {
    conn: &'a Connection,
}

impl<'a> QueryOnlyGuard<'a> {
    fn enter(conn: &'a Connection) -> AppResult<Self> {
        conn.pragma_update(None, "query_only", "ON")?;
        Ok(Self { conn })
    }
}

impl Drop for QueryOnlyGuard<'_> {
    fn drop(&mut self) {
        let _ = self.conn.pragma_update(None, "query_only", "OFF");
    }
}

/// Maps a UI window selection (`window_days`) to the canonical X Creator Analytics period (`7` or `30`).
pub fn canonical_period_days(window_days: u32) -> i64 {
    if window_days <= 7 { 7 } else { 30 }
}

const RANKED_POSTS: &str = "(
    SELECT *, CASE
        WHEN rank_desc <= (total_posts + 9) / 10 THEN 'winner'
        WHEN rank_asc <= (total_posts + 9) / 10 THEN 'flop'
        ELSE 'middle'
    END AS tier
    FROM (
        SELECT *,
            ROW_NUMBER() OVER (ORDER BY impressions DESC, engagement_rate DESC) AS rank_desc,
            ROW_NUMBER() OVER (ORDER BY impressions, engagement_rate) AS rank_asc,
            COUNT(*) OVER () AS total_posts
        FROM v_analytics_winners_flops
        WHERE {scope}
    )
)";

fn is_gallery(spec: &WidgetSpec) -> bool {
    spec.view == AllowedView::VAnalyticsWinnersFlops && spec.options.gallery_mode && spec.group_by.is_empty() && spec.metrics.is_empty()
}

fn sort_of(spec: &WidgetSpec) -> Option<WidgetSort> {
    let best_first = || is_gallery(spec).then(|| WidgetSort { column: "impressions".into(), dir: SortDir::Desc });
    let old_to_new = || spec.group_by.first().filter(|column| is_time(column)).map(|column| WidgetSort { column: column.clone(), dir: SortDir::Asc });
    spec.sort.clone().or_else(best_first).or_else(old_to_new)
}

fn is_time(column: &str) -> bool {
    matches!(column, "day" | "week" | "captured_at" | "published_at")
}

fn rows_that_a_limit_keeps(spec: &WidgetSpec, sort: &WidgetSort) -> Option<String> {
    if is_gallery(spec) {
        return Some("MIN(rank_desc, rank_asc)".into());
    }
    (sort.dir == SortDir::Asc && is_time(&sort.column)).then(|| format!("{} DESC", sort.column))
}

fn window_dates(window_days: u32) -> CoveredDays {
    let now = now_unix_secs();
    CoveredDays { since: Some(format_unix(now - i64::from(window_days) * 86_400)), until: format_unix(now) }
}

fn dates_of_account_total(conn: &Connection, profile_id: &str, window_days: u32, spec: &WidgetSpec) -> AppResult<Option<CoveredDays>> {
    let row = conn
        .query_row(
            "SELECT since, captured_at, followers_since, followers_at FROM v_analytics_account_overview WHERE profile_id = ?1 AND period_days = ?2",
            params![profile_id, canonical_period_days(window_days)],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?)),
        )
        .optional()?;
    let Some((since, captured_at, followers_since, followers_at)) = row else { return Ok(None) };
    Ok(match spec.metrics.first().map(|m| m.column.as_str()) {
        Some("followers_total") => followers_at.map(|until| CoveredDays { since: None, until }),
        Some("follower_delta") if followers_since.is_some() => followers_at.map(|until| CoveredDays { since: followers_since, until }),
        _ => since.map(|since| CoveredDays { since: Some(since), until: captured_at }),
    })
}

fn json_to_sql(val: &serde_json::Value) -> AppResult<SqlValue> {
    match val {
        serde_json::Value::Null => Ok(SqlValue::Null),
        serde_json::Value::Bool(b) => Ok(SqlValue::Integer(if *b { 1 } else { 0 })),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(SqlValue::Integer(i))
            } else if let Some(f) = n.as_f64() {
                Ok(SqlValue::Real(f))
            } else {
                Err(AppError::Validation("unsupported numeric filter value".into()))
            }
        }
        serde_json::Value::String(s) => Ok(SqlValue::Text(s.clone())),
        _ => Err(AppError::Validation("filter value must be scalar (string, number, boolean)".into())),
    }
}

fn sql_ref_to_json(val: ValueRef<'_>) -> serde_json::Value {
    match val {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(i) => serde_json::Value::from(i),
        ValueRef::Real(f) => serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        ValueRef::Text(bytes) => serde_json::Value::String(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(_) => serde_json::Value::Null,
    }
}

/// Compiles and runs a validated [`WidgetSpec`] strictly inside the read-only analytics sandbox.
pub fn execute_widget(
    conn: &Connection,
    profile_id: &str,
    spec: &WidgetSpec,
    page_window_days: Option<u32>,
) -> AppResult<WidgetQueryResult> {
    validate_spec(spec)?;
    let window_days = spec.window_days.or(page_window_days).unwrap_or(DEFAULT_WINDOW_DAYS).clamp(1, MAX_WINDOW_DAYS);

    // Ensure views exist before flipping to query_only = ON.
    super::views::ensure_views(conn)?;

    let mut select_parts: Vec<String> = Vec::new();
    let mut output_columns: Vec<String> = Vec::new();

    if !spec.group_by.is_empty() || !spec.metrics.is_empty() {
        for g in &spec.group_by {
            select_parts.push(g.clone());
            output_columns.push(g.clone());
        }
        for m in &spec.metrics {
            select_parts.push(format!("{} AS {}", m.agg.sql_expr(&m.column), m.alias));
            output_columns.push(m.alias.clone());
        }
    } else {
        for c in &spec.select_columns {
            select_parts.push(c.clone());
            output_columns.push(c.clone());
        }
    }

    let profile = SqlValue::Text(profile_id.to_string());
    let (covers, scope, mut params) = if spec.view == AllowedView::VAnalyticsAccountOverview {
        let days = SqlValue::Integer(canonical_period_days(window_days));
        (dates_of_account_total(conn, profile_id, window_days, spec)?, "profile_id = ? AND period_days = ?".to_string(), vec![profile, days])
    } else {
        let dates = window_dates(window_days);
        let since = dates.since.clone().map_or(SqlValue::Null, SqlValue::Text);
        (Some(dates), format!("profile_id = ? AND {} >= ?", view_time_column(spec.view)), vec![profile, since])
    };
    let (source, mut where_parts) = if spec.view == AllowedView::VAnalyticsWinnersFlops {
        (RANKED_POSTS.replace("{scope}", &scope), vec![])
    } else {
        (spec.view.sql_name().to_string(), vec![scope])
    };

    for f in &spec.filters {
        match f.op {
            FilterOp::Eq => {
                where_parts.push(format!("{} = ?", f.column));
                params.push(json_to_sql(&f.value)?);
            }
            FilterOp::Neq => {
                where_parts.push(format!("{} != ?", f.column));
                params.push(json_to_sql(&f.value)?);
            }
            FilterOp::Gt => {
                where_parts.push(format!("{} > ?", f.column));
                params.push(json_to_sql(&f.value)?);
            }
            FilterOp::Gte => {
                where_parts.push(format!("{} >= ?", f.column));
                params.push(json_to_sql(&f.value)?);
            }
            FilterOp::Lt => {
                where_parts.push(format!("{} < ?", f.column));
                params.push(json_to_sql(&f.value)?);
            }
            FilterOp::Lte => {
                where_parts.push(format!("{} <= ?", f.column));
                params.push(json_to_sql(&f.value)?);
            }
            FilterOp::Contains => {
                let needle = f
                    .value
                    .as_str()
                    .ok_or_else(|| AppError::Validation("contains filter requires a string value".into()))?;
                where_parts.push(format!("lower({}) LIKE lower(?)", f.column));
                params.push(SqlValue::Text(format!("%{needle}%")));
            }
            FilterOp::In => {
                let arr = f
                    .value
                    .as_array()
                    .ok_or_else(|| AppError::Validation("'in' filter requires an array".into()))?;
                let placeholders = vec!["?"; arr.len()].join(", ");
                where_parts.push(format!("{} IN ({placeholders})", f.column));
                for item in arr {
                    params.push(json_to_sql(item)?);
                }
            }
        }
    }

    let mut sql = format!("SELECT {}, COUNT(*) OVER ()", select_parts.join(", "));
    let sort = sort_of(spec);
    let kept = sort.as_ref().and_then(|sort| rows_that_a_limit_keeps(spec, sort));
    if let (Some(sort), Some(_)) = (&sort, &kept) {
        sql.push_str(&format!(", {} AS sort_key", sort.column));
    }
    sql.push_str(&format!(" FROM {source}"));
    if !where_parts.is_empty() {
        sql.push_str(&format!(" WHERE {}", where_parts.join(" AND ")));
    }

    if !spec.group_by.is_empty() {
        sql.push_str(&format!(" GROUP BY {}", spec.group_by.join(", ")));
    }

    let dir = |sort: &WidgetSort| match sort.dir {
        SortDir::Asc => "ASC",
        SortDir::Desc => "DESC",
    };
    match (&sort, kept) {
        (Some(sort), Some(kept)) => sql = format!("SELECT * FROM ({sql} ORDER BY {kept} LIMIT ?) ORDER BY sort_key {}", dir(sort)),
        (Some(sort), None) => sql.push_str(&format!(" ORDER BY {} {} LIMIT ?", sort.column, dir(sort))),
        (None, _) => sql.push_str(" LIMIT ?"),
    }
    params.push(SqlValue::Integer(i64::from(spec.limit)));

    let _guard = QueryOnlyGuard::enter(conn)?;
    let mut stmt = conn.prepare(&sql)?;
    let mut rows_out: Vec<BTreeMap<String, serde_json::Value>> = Vec::new();
    let mut total_rows = 0;
    let mut q_rows = stmt.query(rusqlite::params_from_iter(params.iter()))?;
    while let Some(row) = q_rows.next()? {
        let mut map = BTreeMap::new();
        for (idx, col) in output_columns.iter().enumerate() {
            let v = row.get_ref(idx)?;
            map.insert(col.clone(), sql_ref_to_json(v));
        }
        rows_out.push(map);
        total_rows = row.get(output_columns.len())?;
    }

    Ok(WidgetQueryResult {
        columns: output_columns,
        row_count: rows_out.len(),
        rows: rows_out,
        total_rows,
        window_days,
        covers,
        executed_view: spec.view.sql_name().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::spec::{AggFn, AllowedView, ChartType, WidgetFilter, WidgetMetric, WidgetOptions, WidgetSort};
    use crate::storage::{open, repo};
    use crate::util::now_rfc3339;
    use tempfile::tempdir;

    fn seed_db() -> (tempfile::TempDir, Connection, String) {
        let dir = tempdir().unwrap();
        let (conn, _) = open(&dir.path().join("a.db"), &dir.path().join("b")).unwrap();
        let pid = repo::ensure_default_profile(&conn, "/tmp/p").unwrap();
        let now = now_rfc3339();

        conn.execute(
            "INSERT INTO observed_posts (id, profile_id, platform_post_id, author_handle, author_followers, text, feed_source, posted_at, first_seen_at, metrics_at_capture_json)
             VALUES ('op1', ?1, 'src1', 'naval', 250000, 'Build leverage', 'for_you', ?2, ?2, '{}')",
            rusqlite::params![pid, now],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO reply_drafts (id, profile_id, observed_post_id, initial_text, edited_text, edit_distance, model_used, style_guide_version, draft_kind, actions_json, status, published_at, published_post_id, created_at)
             VALUES ('rd1', ?1, 'op1', 'Great point', 'Sharp point', 4, 'claude-sonnet-4', 1, 'reply', '[\"like\",\"reply\"]', 'published', ?2, 'p_claude', ?2)",
            rusqlite::params![pid, now],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO reply_drafts (id, profile_id, observed_post_id, initial_text, edited_text, edit_distance, model_used, style_guide_version, draft_kind, actions_json, status, published_at, published_post_id, created_at)
             VALUES ('rd2', ?1, 'op1', 'Funny take', 'Funny take edited', 12, 'grok-4.6', 1, 'reply', '[\"reply\"]', 'published', ?2, 'p_grok', ?2)",
            rusqlite::params![pid, now],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours, impressions, likes, replies, reposts, bookmarks, engagement_rate)
             VALUES ('s1', ?1, 'post', 'p_claude', 'reply', 'rd1', ?2, 24.0, 4200, 120, 14, 9, 30, 4.12)",
            rusqlite::params![pid, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours, impressions, likes, replies, reposts, bookmarks, engagement_rate)
             VALUES ('s2', ?1, 'post', 'p_grok', 'reply', 'rd2', ?2, 24.0, 1800, 40, 5, 2, 10, 3.17)",
            rusqlite::params![pid, now],
        )
        .unwrap();
        // External post not in drafts
        conn.execute(
            "INSERT INTO analytics_snapshots (id, profile_id, scope, platform_post_id, draft_kind, draft_id, captured_at, age_hours, impressions, likes, replies, reposts, bookmarks, engagement_rate, raw_json)
             VALUES ('s3', ?1, 'post', 'p_ext', 'external', NULL, ?2, 12.0, 900, 15, 2, 1, 3, 2.33, '{\"text\":\"Manual tweet\"}')",
            rusqlite::params![pid, now],
        )
        .unwrap();

        (dir, conn, pid)
    }

    #[test]
    fn executes_model_breakdown_and_filters_safely() {
        let (_d, conn, pid) = seed_db();
        let spec = WidgetSpec {
            title: "By Model".into(),
            view: AllowedView::VAnalyticsByModel,
            chart_type: ChartType::Bar,
            group_by: vec!["model_family".into()],
            metrics: vec![
                WidgetMetric { column: "impressions".into(), agg: AggFn::Avg, alias: "avg_impressions".into() },
                WidgetMetric { column: "edit_distance".into(), agg: AggFn::Avg, alias: "avg_edit_distance".into() },
            ],
            select_columns: vec![],
            filters: vec![WidgetFilter {
                column: "draft_kind".into(),
                op: FilterOp::Eq,
                value: serde_json::json!("reply"),
            }],
            sort: Some(WidgetSort { column: "avg_impressions".into(), dir: SortDir::Desc }),
            limit: 10,
            window_days: None,
            options: WidgetOptions::default(),
        };

        let res = execute_widget(&conn, &pid, &spec, None).unwrap();
        assert_eq!(res.row_count, 2);
        assert_eq!(res.rows[0]["model_family"], "Claude");
        assert_eq!(res.rows[0]["avg_impressions"], 4200.0);
        assert_eq!(res.rows[0]["avg_edit_distance"], 4.0);
        assert_eq!(res.rows[1]["model_family"], "Grok");
        assert_eq!(res.rows[1]["avg_edit_distance"], 12.0);
    }

    #[test]
    fn winners_flops_and_external_flags_work_and_connection_remains_writable_after_guard() {
        let (_d, conn, pid) = seed_db();
        let spec = WidgetSpec {
            title: "Winners & Flops".into(),
            view: AllowedView::VAnalyticsWinnersFlops,
            chart_type: ChartType::Table,
            group_by: vec![],
            metrics: vec![],
            select_columns: vec!["platform_post_id".into(), "tier".into(), "is_external".into(), "impressions".into()],
            filters: vec![],
            sort: Some(WidgetSort { column: "impressions".into(), dir: SortDir::Desc }),
            limit: 20,
            window_days: None,
            options: WidgetOptions::default(),
        };
        let res = execute_widget(&conn, &pid, &spec, None).unwrap();
        assert_eq!(res.row_count, 3);
        assert_eq!(res.rows[0]["tier"], "winner");
        assert_eq!(res.rows[2]["tier"], "flop");
        assert_eq!(res.rows[2]["is_external"], 1);

        // Verify query_only pragma was restored cleanly after execute_widget.
        repo::set_setting(&conn, "after_sandbox_check", "ok").unwrap();
    }
}
