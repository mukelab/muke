//! 备份写操作：JSON 备份导出/导入与自动备份设置。
use super::Input;
use crate::{
    app::App,
    error::{Error, Result},
};
use serde_json::{Value, json};
use std::sync::LazyLock;

/// JSON 备份导出：动态/文章/修订/墓碑/评论/设置与上传图片（不含壁纸原图及插件业务表）。
pub async fn backup_export(app: &App) -> Result<Value> {
    let settings: Vec<(String, String)> = sqlx::query_as("SELECT key,value FROM settings")
        .fetch_all(&app.db)
        .await?;
    let posts = sqlx::query("SELECT * FROM posts ORDER BY id")
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(crate::app::row_json)
        .collect::<Vec<_>>();
    let articles = sqlx::query("SELECT * FROM articles ORDER BY id")
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(crate::app::row_json)
        .collect::<Vec<_>>();
    let revisions = sqlx::query("SELECT * FROM article_revisions ORDER BY id")
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(crate::app::row_json)
        .collect::<Vec<_>>();
    let storage =
        sqlx::query("SELECT plugin,key,value,updated_at FROM plugin_storage ORDER BY plugin,key")
            .fetch_all(&app.db)
            .await?
            .into_iter()
            .map(crate::app::row_json)
            .collect::<Vec<_>>();
    let tombstones = sqlx::query("SELECT * FROM plugin_tombstones ORDER BY plugin,key")
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(crate::app::row_json)
        .collect::<Vec<_>>();
    let comments = sqlx::query("SELECT id,kind,target_id,author,email,site,content,created_at,status,reply_to FROM comments ORDER BY id")
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(crate::app::row_json)
        .collect::<Vec<_>>();
    let mut uploads = serde_json::Map::new();
    let mut entries = tokio::fs::read_dir(app.data.join("uploads")).await?;
    while let Some(entry) = entries.next_entry().await? {
        if entry.file_type().await?.is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(data) = tokio::fs::read(entry.path()).await.ok().map(|bytes| {
                use base64::Engine;
                base64::engine::general_purpose::STANDARD.encode(bytes)
            }) {
                uploads.insert(name, Value::String(data));
            }
        }
    }
    Ok(json!({
        "app":"mkblog","version":1,"created_at":app.config.now(),
        "settings":settings.into_iter().map(|(key,value)|(key,Value::String(value))).collect::<serde_json::Map<_,_>>(),
        "posts":posts,"articles":articles,"article_revisions":revisions,
        "tombstones":tombstones,"storage":storage,"comments":comments,"uploads":uploads,
    }))
}

/// JSON 备份导入：整体替换内容表与设置（登录账号保留），上传图片原子替换、失败回滚。
pub(super) async fn import(app: &App, input: Value) -> Result<Value> {
    if input["app"] != "mkblog" {
        return Err(Error::invalid("备份文件格式不正确"));
    }
    static UPLOAD_NAME: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[a-f0-9]{32}\.(jpg|png|webp|gif|avif)$").unwrap());
    let _guard = app.content_lock.write().await;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    async {
        for table in [
            "DELETE FROM posts",
            "DELETE FROM articles",
            "DELETE FROM article_revisions",
            "DELETE FROM comments",
            "DELETE FROM plugin_tombstones",
            "DELETE FROM plugin_storage",
            "DELETE FROM settings",
        ] {
            sqlx::query(table).execute(&mut *tx).await?;
        }
        for (key, value) in input["settings"].as_object().into_iter().flatten() {
            sqlx::query("INSERT INTO settings(key,value) VALUES(?,?)")
                .bind(key)
                .bind(value.as_str().unwrap_or_default())
                .execute(&mut *tx)
                .await?;
        }
        for post in input["posts"].as_array().into_iter().flatten() {
            sqlx::query("INSERT INTO posts(id,content,images,meta,created_at,updated_at,source,source_key,link,pinned,deleted_at) VALUES(?,?,?,?,?,?,?,?,?,?,?)")
                .bind(post["id"].as_i64())
                .bind(post["content"].as_str().unwrap_or_default())
                .bind(post["images"].as_str().unwrap_or("[]"))
                .bind(post["meta"].as_str().unwrap_or(""))
                .bind(post["created_at"].as_str().unwrap_or_default())
                .bind(post["updated_at"].as_str().unwrap_or_default())
                .bind(post["source"].as_str().unwrap_or_default())
                .bind(post["source_key"].as_str().unwrap_or_default())
                .bind(post["link"].as_str().unwrap_or_default())
                .bind(if post["pinned"] != 0 && post["pinned"] != Value::Null { 1 } else { 0 })
                .bind(post["deleted_at"].as_str())
                .execute(&mut *tx)
                .await?;
        }
        for article in input["articles"].as_array().into_iter().flatten() {
            sqlx::query("INSERT INTO articles(id,title,content,format,tags,draft,images,created_at,updated_at,deleted_at) VALUES(?,?,?,?,?,?,?,?,?,?)")
                .bind(article["id"].as_i64())
                .bind(article["title"].as_str().unwrap_or_default())
                .bind(article["content"].as_str().unwrap_or_default())
                .bind(if article["format"].as_str() == Some("html") { "html" } else { "md" })
                .bind(article["tags"].as_str().unwrap_or_default())
                .bind(if article["draft"] == 1 { 1 } else { 0 })
                .bind(article["images"].as_str().unwrap_or("[]"))
                .bind(article["created_at"].as_str().unwrap_or_default())
                .bind(article["updated_at"].as_str().unwrap_or_default())
                .bind(article["deleted_at"].as_str())
                .execute(&mut *tx)
                .await?;
        }
        for revision in input["article_revisions"].as_array().into_iter().flatten() {
            sqlx::query("INSERT INTO article_revisions(id,article_id,title,content,format,tags,draft,images,updated_at,saved_at) SELECT ?,id,?,?,?,?,?,?,?,? FROM articles WHERE id=?")
                .bind(revision["id"].as_i64())
                .bind(revision["title"].as_str().unwrap_or_default())
                .bind(revision["content"].as_str().unwrap_or_default())
                .bind(if revision["format"].as_str() == Some("html") { "html" } else { "md" })
                .bind(revision["tags"].as_str().unwrap_or_default())
                .bind(if revision["draft"] == 1 { 1 } else { 0 })
                .bind(revision["images"].as_str().unwrap_or("[]"))
                .bind(revision["updated_at"].as_str().unwrap_or_default())
                .bind(revision["saved_at"].as_str().unwrap_or_default())
                .bind(revision["article_id"].as_i64().unwrap_or_default())
                .execute(&mut *tx)
                .await?;
        }
        for item in input["storage"].as_array().into_iter().flatten() {
            sqlx::query("INSERT INTO plugin_storage(plugin,key,value,updated_at) VALUES(?,?,?,?)")
                .bind(item["plugin"].as_str().unwrap_or_default())
                .bind(item["key"].as_str().unwrap_or_default())
                .bind(item["value"].as_str().unwrap_or_default())
                .bind(item["updated_at"].as_str().unwrap_or_default())
                .execute(&mut *tx)
                .await?;
        }
        for tombstone in input["tombstones"].as_array().into_iter().flatten() {
            sqlx::query("INSERT OR IGNORE INTO plugin_tombstones(key,plugin,deleted_at) VALUES(?,?,?)")
                .bind(tombstone["key"].as_str().unwrap_or_default())
                .bind(tombstone["plugin"].as_str().unwrap_or_default())
                .bind(tombstone["deleted_at"].as_str().unwrap_or_default())
                .execute(&mut *tx)
                .await?;
        }
        for comment in input["comments"].as_array().into_iter().flatten() {
            sqlx::query("INSERT INTO comments(id,kind,target_id,author,email,site,content,created_at,status,reply_to) VALUES(?,?,?,?,?,?,?,?,?,?)")
                .bind(comment["id"].as_i64())
                .bind(if comment["kind"].as_str() == Some("article") { "article" } else { "post" })
                .bind(comment["target_id"].as_i64().unwrap_or_default())
                .bind(comment["author"].as_str().unwrap_or_default().chars().take(40).collect::<String>())
                .bind(comment["email"].as_str().unwrap_or_default())
                .bind(comment["site"].as_str().unwrap_or_default())
                .bind(comment["content"].as_str().unwrap_or_default())
                .bind(comment["created_at"].as_str().unwrap_or_default())
                .bind(match comment["status"].as_str() {
                    Some("pending") => "pending",
                    Some("spam") => "spam",
                    _ => "approved",
                })
                .bind(comment["reply_to"].as_i64())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        // 数据库提交成功后原子替换上传图片；失败恢复原文件
        let uploads = app.data.join("uploads");
        tokio::fs::create_dir_all(&uploads).await?;
        for (name, data) in input["uploads"].as_object().into_iter().flatten() {
            if !UPLOAD_NAME.is_match(name) {
                continue;
            }
            let Some(bytes) = data
                .as_str()
                .and_then(|data| {
                    use base64::Engine;
                    base64::engine::general_purpose::STANDARD.decode(data).ok()
                })
            else {
                continue;
            };
            let staged = uploads.join(format!(".restore-{}", name));
            if let Err(error) = async {
                tokio::fs::write(&staged, &bytes).await?;
                let target = uploads.join(name);
                let previous = if tokio::fs::try_exists(&target).await? {
                    let previous = uploads.join(format!(".previous-{}", name));
                    tokio::fs::rename(&target, &previous).await?;
                    Some(previous)
                } else {
                    None
                };
                tokio::fs::rename(&staged, &target).await?;
                Ok::<_, anyhow::Error>(previous)
            }
            .await
            {
                return Err(Error::Internal(format!("导入失败：{error}")));
            }
        }
        Ok(json!({
            "ok":true,
            "posts":input["posts"].as_array().map(|posts| posts.len()).unwrap_or(0),
            "articles":input["articles"].as_array().map(|articles| articles.len()).unwrap_or(0),
        }))
    }
    .await
}

/// 保存自动备份设置：开关、间隔（1–720 小时）与保留数量（1–30 份）。
pub(super) async fn save_settings(app: &App, input: &Input) -> Result<Value> {
    let enabled = input.value["enabled"].as_i64().unwrap_or(-1);
    let hours = input.value["interval_hours"].as_i64().unwrap_or(0);
    let keep = input.value["keep"].as_i64().unwrap_or(0);
    if !matches!(enabled, 0 | 1) || !(1..=720).contains(&hours) || !(1..=30).contains(&keep) {
        return Err(Error::invalid(
            "备份间隔需为 1–720 小时，保留数量需为 1–30 份",
        ));
    }
    let _guard = app.content_lock.write().await;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    for (key, value) in [
        ("backup_enabled", enabled.to_string()),
        ("backup_interval_hours", hours.to_string()),
        ("backup_keep", keep.to_string()),
    ] {
        sqlx::query("INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
            .bind(key)
            .bind(value)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(json!({"ok":true}))
}
