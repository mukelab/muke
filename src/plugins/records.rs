use crate::{
    app::App,
    content,
    error::{Error, Result},
};
use serde_json::{Value, json};

pub async fn manage(app: &App, input: &Value) -> Result<Value> {
    let plugin = app.plugins.get(input["id"].as_str().unwrap_or(""))?;
    let source = plugin.id();
    let collection = input["collection"].as_str().unwrap_or("");
    let op = input["op"].as_str().unwrap_or("");
    if !matches!(op, "list" | "update" | "delete") {
        return Err(Error::invalid("数据管理操作无效"));
    }
    let page = input["page"].as_u64().unwrap_or(0);
    if page > i32::MAX as u64 || input["q"].as_str().unwrap_or("").chars().count() > 200 {
        return Err(Error::invalid("分页或搜索参数无效"));
    }
    if collection != "posts" {
        if !plugin.manifest()["record_collections"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["id"] == collection))
        {
            return Err(Error::not_found("数据集合不存在"));
        }
        let mut params = input.clone();
        params["action"] = json!("manage_records");
        return plugin.admin(app, params).await;
    }
    if op == "list" {
        let q = input["q"].as_str().unwrap_or("").trim();
        let mut rows: Vec<Value> = sqlx::query("SELECT CAST(id AS TEXT) AS id,source_key AS title,content,images,created_at,link,meta FROM posts WHERE source=? AND (instr(lower(content),lower(?))>0 OR instr(lower(source_key),lower(?))>0) ORDER BY id DESC LIMIT 26 OFFSET ?")
            .bind(source).bind(q).bind(q).bind((page*25) as i64).fetch_all(&app.db).await?.into_iter().map(crate::app::row_json).collect();
        let more = rows.len() > 25;
        rows.truncate(25);
        for row in &mut rows {
            row["meta"] =
                serde_json::from_str(row["meta"].as_str().unwrap_or("")).unwrap_or(Value::Null);
            row["images"] =
                crate::api::post_images(app, row["images"].as_str().unwrap_or("[]")).await?;
        }
        return Ok(json!({"items":rows,"more":more}));
    }
    let id = input["record"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .ok_or_else(|| Error::invalid("记录编号无效"))?;
    if op == "delete" {
        return content::delete_post_from(app, id, Some(source)).await;
    }
    let text = input["content"]
        .as_str()
        .ok_or_else(|| Error::invalid("缺少正文"))?
        .trim();
    let _guard = app.content_lock.write().await;
    let changed = sqlx::query("UPDATE posts SET content=?,updated_at=? WHERE id=? AND source=? AND (?<>'' OR json_array_length(images)>0)")
        .bind(text).bind(app.config.now()).bind(id).bind(source).bind(text).execute(&app.db).await?;
    if changed.rows_affected() == 0 {
        return Err(Error::invalid("记录不存在，或纯文字动态的正文为空"));
    }
    Ok(json!({"ok":true}))
}
