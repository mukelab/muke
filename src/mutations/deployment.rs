//! 部署相关写操作：Netlify 凭据保存、发起部署与取消。
use super::Input;
use crate::{
    app::App,
    config::Settings,
    error::{Error, Result},
};
use serde_json::{Value, json};
use std::sync::LazyLock;

static SITE_ID: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^[A-Za-z0-9-]+$").unwrap());

/// 保存 Netlify 凭据；token 与站点 ID 均留空表示清除配置。
pub(super) async fn netlify_save(app: &App, input: &Input) -> Result<Value> {
    let field = |key: &str| input.value[key].as_str().unwrap_or("").trim().to_owned();
    let (token, site) = (field("token"), field("site"));
    if token.is_empty() && site.is_empty() {
        let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("DELETE FROM settings WHERE key IN ('netlify_token','netlify_site')")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Ok(json!({"ok":true}));
    }
    if !SITE_ID.is_match(&site) {
        return Err(Error::invalid("站点 ID 格式不正确"));
    }
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    if !token.is_empty() {
        sqlx::query("INSERT INTO settings(key,value) VALUES('netlify_token',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
            .bind(&token)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("INSERT INTO settings(key,value) VALUES('netlify_site',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
        .bind(&site)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(json!({"ok":true}))
}

/// 一键部署：校验凭据齐备后取消排队中的自动部署并提交部署任务。
pub(super) async fn deploy(app: &App) -> Result<Value> {
    let settings = Settings::load(app).await?;
    if settings.get("netlify_site").is_empty() || settings.get("netlify_token").is_empty() {
        return Err(Error::invalid("请先填写并保存 Netlify 令牌和站点 ID"));
    }
    crate::deploy::clear_pending(app)
        .await
        .map_err(crate::tasks::api_error)?;
    let id = crate::tasks::submit(&app.tasks, &crate::tasks::Task::Deploy {})
        .await
        .map_err(crate::tasks::api_error)?;
    Ok(json!({"ok":true,"task_id":id}))
}

/// 取消进行中的部署（排队或执行中）；没有可取消任务时返回 409。
pub(super) async fn cancel(app: &App) -> Result<Value> {
    let rows: Vec<(i64,)> = sqlx::query_as(
        "SELECT id FROM jobs WHERE kind='deploy' AND state IN ('queued','running') ORDER BY id",
    )
    .fetch_all(&app.tasks)
    .await
    .map_err(|error| crate::tasks::api_error(error.into()))?;
    if rows.is_empty() {
        return Err(Error::Http(
            axum::http::StatusCode::CONFLICT,
            "当前没有进行中的部署".into(),
        ));
    }
    let mut cancelled = false;
    for (id,) in rows {
        cancelled |= crate::tasks::cancel(&app.tasks, id)
            .await
            .map_err(crate::tasks::api_error)?;
    }
    Ok(json!({"ok":true,"cancelled":cancelled}))
}
