use super::{App, cursor, next_cursor, text};
use crate::error::{Error, Result};
use serde_json::{Value, json};
use std::collections::HashMap;

/// 动态列表/详情。source 供插件数据端点复用并按前缀过滤；无 source 时排除
/// in_feed 关闭的插件来源。附带点赞数、评论数、图片元信息与下一页游标。
pub async fn posts_filtered(
    app: &App,
    params: &HashMap<String, String>,
    source: Option<(&str, Option<String>)>,
) -> Result<Value> {
    let limit = params
        .get("limit")
        .map(|s| s.parse::<i64>().unwrap_or(0))
        .unwrap_or(30)
        .clamp(1, 100);
    let id = params
        .get("id")
        .map(|value| value.parse::<i64>())
        .transpose()
        .map_err(|_| Error::invalid("动态 ID 无效"))?;
    if id.is_some_and(|id| id <= 0) {
        return Err(Error::invalid("动态 ID 无效"));
    }
    let search: String = text(params, "q").trim().chars().take(200).collect();
    let pattern = format!("%{search}%");
    let hidden = if source.is_none() {
        crate::plugins::hidden_sources(app).await?
    } else {
        Vec::new()
    };
    let hidden = json!(hidden).to_string();
    let (source, prefix) = source.unwrap_or(("", None));
    let prefix = prefix.unwrap_or_default();
    let filter = "(? IS NULL OR id=?) AND deleted_at IS NULL AND content LIKE ? AND source NOT IN (SELECT value FROM json_each(?)) AND (?='' OR source=?) AND (?='' OR source_key LIKE ?)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM posts WHERE {filter}"))
        .bind(id)
        .bind(id)
        .bind(&pattern)
        .bind(&hidden)
        .bind(source)
        .bind(source)
        .bind(&prefix)
        .bind(&prefix)
        .fetch_one(&app.db)
        .await?;
    let c = cursor(params, true)?;
    let extra = if c.is_some() {
        " AND (pinned,created_at,id) < (?,?,?)"
    } else {
        ""
    };
    let sql = format!(
        "SELECT p.*, (SELECT COUNT(*) FROM post_likes l WHERE l.post_id=p.id) AS like_count, (SELECT COUNT(*) FROM comments c WHERE c.kind='post' AND c.target_id=p.id AND c.status='approved') AS comment_count FROM posts p WHERE {filter}{extra} ORDER BY pinned DESC,created_at DESC,id DESC LIMIT ?"
    );
    let mut query = sqlx::query(&sql)
        .bind(id)
        .bind(id)
        .bind(&pattern)
        .bind(&hidden)
        .bind(source)
        .bind(source)
        .bind(&prefix)
        .bind(&prefix);
    if let Some(v) = &c {
        query = query
            .bind(v[0].as_i64().unwrap())
            .bind(v[1].as_str().unwrap())
            .bind(v[2].as_i64().unwrap());
    }
    let mut items: Vec<Value> = query
        .bind(limit + 1)
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(crate::app::row_json)
        .collect();
    let more = items.len() > limit as usize;
    items.truncate(limit as usize);
    let next = next_cursor(&items, more, true);
    for item in &mut items {
        item["images"] = post_images(app, item["images"].as_str().unwrap_or("[]")).await?;
        item["meta"] =
            serde_json::from_str(item["meta"].as_str().unwrap_or("")).unwrap_or(json!([]));
        if let Some(reference) = item["meta"]
            .get("avatar")
            .and_then(Value::as_str)
            .map(str::to_owned)
        {
            item["meta"]["avatar"] = super::media::upload_info(app, &reference)
                .await
                .unwrap_or(Value::Null);
        }
    }
    Ok(json!({"posts":items,"total":total,"next_cursor":next}))
}

pub(crate) async fn post_images(app: &App, encoded: &str) -> Result<Value> {
    let refs: Vec<String> = serde_json::from_str(encoded).unwrap_or_default();
    let mut images = Vec::new();
    for reference in refs {
        if let Some(value) = super::media::upload_info(app, &reference).await {
            images.push(value);
        } else if let Some(value) = crate::plugins::resolve_ref(app, &reference).await? {
            images.push(value);
        }
    }
    Ok(json!(images))
}
