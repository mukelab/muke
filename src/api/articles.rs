use super::{App, cursor, next_cursor, text};
use crate::app::row_json;
use crate::error::{Error, Result};
use serde_json::{Value, json};
use std::collections::HashMap;

/// 文章列表/详情：详情附渲染 HTML；列表按草稿/搜索/标签过滤并附标签统计。
pub(crate) async fn articles(
    app: &App,
    params: &HashMap<String, String>,
    admin: bool,
) -> Result<Value> {
    if params.contains_key("id") {
        let id = text(params, "id").parse::<i64>().unwrap_or(0);
        let row = sqlx::query("SELECT a.*, (SELECT COUNT(*) FROM comments c WHERE c.kind='article' AND c.target_id=a.id AND c.status='approved') AS comment_count FROM articles a WHERE a.id=? AND deleted_at IS NULL AND (draft=0 OR ?)").bind(id).bind(admin).fetch_optional(&app.db).await?;
        let mut article = row
            .map(row_json)
            .ok_or_else(|| Error::not_found("文章不存在"))?;
        article["html"] = json!(crate::render::article(&article));
        return Ok(json!({"article":article}));
    }
    let draft = i64::from(!matches!(text(params, "draft"), "" | "0"));
    if draft != 0 && !admin {
        return Err(Error::unauthorized());
    }
    let limit = params
        .get("limit")
        .map(|s| s.parse::<i64>().unwrap_or(0))
        .unwrap_or(30)
        .clamp(1, 100);
    let search: String = text(params, "q").trim().chars().take(200).collect();
    let tag: String = text(params, "tag").chars().take(20).collect();
    let pattern = format!("%{search}%");
    let filter = "draft=? AND deleted_at IS NULL AND (title LIKE ? OR content LIKE ? OR tags LIKE ?) AND (?='' OR instr(',' || tags || ',',?)>0)";
    let tag_match = format!(",{tag},");
    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM articles WHERE {filter}"))
        .bind(draft)
        .bind(&pattern)
        .bind(&pattern)
        .bind(&pattern)
        .bind(&tag)
        .bind(&tag_match)
        .fetch_one(&app.db)
        .await?;
    let c = cursor(params, false)?;
    let extra = if c.is_some() {
        " AND (created_at,id)<(?,?)"
    } else {
        ""
    };
    let sql = format!(
        "SELECT a.*, (SELECT COUNT(*) FROM comments c WHERE c.kind='article' AND c.target_id=a.id AND c.status='approved') AS comment_count FROM articles a WHERE {filter}{extra} ORDER BY created_at DESC,id DESC LIMIT ?"
    );
    let mut query = sqlx::query(&sql)
        .bind(draft)
        .bind(&pattern)
        .bind(&pattern)
        .bind(&pattern)
        .bind(&tag)
        .bind(&tag_match);
    if let Some(v) = &c {
        query = query
            .bind(v[0].as_str().unwrap())
            .bind(v[1].as_i64().unwrap());
    }
    let mut items: Vec<Value> = query
        .bind(limit + 1)
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(row_json)
        .collect();
    let more = items.len() > limit as usize;
    items.truncate(limit as usize);
    let next = next_cursor(&items, more, false);
    for item in &mut items {
        crate::render::summarize(item);
    }
    let mut result = json!({"articles":items,"total":total,"next_cursor":next});
    if draft == 0 && text(params, "cursor").is_empty() {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT tags,COUNT(*) FROM articles WHERE draft=0 AND deleted_at IS NULL AND tags<>'' GROUP BY tags",
        )
        .fetch_all(&app.db)
        .await?;
        let mut tags = serde_json::Map::new();
        for (names, count) in rows {
            for name in names.split(',') {
                let n = tags.get(name).and_then(Value::as_i64).unwrap_or(0);
                tags.insert(name.into(), json!(n + count));
            }
        }
        result["tags"] = if tags.is_empty() {
            json!([])
        } else {
            Value::Object(tags)
        };
    }
    Ok(result)
}
