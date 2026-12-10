//! 旧式 `/api?action=…` 读端点。按资源拆分到子模块，本模块只保留派发器与共享查询助手。
mod articles;
mod media;
mod posts;
mod state;

pub use crate::app::App;
pub use crate::app::row_json;
pub use media::{image_file, upload_name};
pub(crate) use posts::post_images;
pub use posts::posts_filtered;
pub use state::public_state;

use crate::{
    auth::Session,
    config::Settings,
    error::{Error, Result},
};
use axum::{
    Json,
    extract::{Extension, Query, State},
    response::Response,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::collections::HashMap;

pub(crate) fn text<'a>(params: &'a HashMap<String, String>, name: &str) -> &'a str {
    params.get(name).map(String::as_str).unwrap_or("")
}

/// 解码并校验分页游标：动态为 [pinned,created_at,id]，文章为 [created_at,id]。
pub(crate) fn cursor(params: &HashMap<String, String>, post: bool) -> Result<Option<Vec<Value>>> {
    let raw = text(params, "cursor");
    if raw.is_empty() {
        return Ok(None);
    }
    let value = STANDARD
        .decode(raw)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok());
    let valid = value.as_ref().is_some_and(|v| {
        if post {
            v.len() == 3
                && matches!(v[0].as_i64(), Some(0 | 1))
                && v[1].is_string()
                && v[2].is_i64()
        } else {
            v.len() == 2 && v[0].is_string() && v[1].is_i64()
        }
    });
    if !valid {
        return Err(Error::invalid("分页游标无效"));
    }
    Ok(value)
}

/// 由本页最后一条记录生成下一页游标；无更多页时为 null。
pub(crate) fn next_cursor(items: &[Value], more: bool, post: bool) -> Value {
    if !more {
        return Value::Null;
    }
    let last = items.last().unwrap();
    let values = if post {
        json!([last["pinned"], last["created_at"], last["id"]])
    } else {
        json!([last["created_at"], last["id"]])
    };
    json!(STANDARD.encode(values.to_string()))
}

pub async fn api(
    State(app): State<App>,
    Query(params): Query<HashMap<String, String>>,
    Extension(session): Extension<Session>,
) -> Result<Response> {
    use axum::response::IntoResponse;
    let action = params.get("action").map(String::as_str).unwrap_or("state");
    if action == "download-static" {
        return media::static_site_zip(&app, &session).await;
    }
    let value = match action {
        "state" => state::state(&app, &session).await?,
        "posts" => posts::posts_filtered(&app, &params, None).await?,
        "backup-export" => {
            session.require_admin()?;
            crate::mutations::backup_export(&app).await?
        }
        "tasks" => {
            session.require_admin()?;
            let settings = Settings::load(&app).await?;
            let next_run: Option<i64> =
                sqlx::query_scalar("SELECT next_run FROM schedules WHERE key='backup'")
                    .fetch_optional(&app.tasks)
                    .await
                    .map_err(|error| crate::tasks::api_error(error.into()))?;
            json!({
                "jobs":crate::tasks::list(&app.tasks).await.map_err(crate::tasks::api_error)?,
                "backup":{
                    "enabled":settings.enabled("backup_enabled"),
                    "interval_hours":settings.number("backup_interval_hours").max(1),
                    "keep":settings.number("backup_keep").max(1),
                    "next_run":next_run,
                    "directory":app.data.join("backups"),
                    "files":crate::backup::files(&app).await.map_err(crate::tasks::api_error)?,
                }
            })
        }
        "deploy-status" => {
            session.require_admin()?;
            deployment_status(&app).await?
        }
        "plugins" => {
            session.require_admin()?;
            crate::plugins::admin_list(&app).await?
        }
        "plugin-index" => {
            session.require_admin()?;
            // 官方插件索引：默认指向 muke-plugins 仓库，可用 plugin_index_url 覆盖
            let settings = Settings::load(&app).await?;
            let url = {
                let custom = settings.get("plugin_index_url");
                if custom.is_empty() {
                    "https://raw.githubusercontent.com/mukelab/muke-plugins/master/plugins/index.json"
                } else {
                    custom
                }
            };
            let (status, body) = app
                .network
                .request(
                    url,
                    "GET",
                    &[],
                    None,
                    None,
                    std::time::Duration::from_secs(20),
                    // 索引地址是管理员设置，允许指向内网 raw 服务（与 http.fetch 能力一致）
                    true,
                    1024 * 1024,
                    &app.shutdown,
                )
                .await
                .map_err(|error| Error::invalid(format!("插件索引获取失败：{error}")))?;
            if !(200..300).contains(&status) {
                return Err(Error::invalid(format!("插件索引服务返回 HTTP {status}")));
            }
            let index: Value =
                serde_json::from_slice(&body).map_err(|_| Error::invalid("插件索引格式无效"))?;
            if !index["plugins"].is_array() {
                return Err(Error::invalid("插件索引缺少 plugins 数组"));
            }
            index
        }
        "recycle-bin" => {
            session.require_admin()?;
            crate::content::recycle_bin(&app).await?
        }
        "plugin-environment" => {
            session.require_admin()?;
            crate::plugins::install::environment().await
        }
        "llm-profiles" => {
            session.require_admin()?;
            crate::llm::list(&app).await?
        }
        "task-log" => {
            session.require_admin()?;
            let id = text(&params, "id")
                .parse::<i64>()
                .map_err(|_| Error::invalid("任务编号无效"))?;
            let output: Option<String> =
                sqlx::query_scalar("SELECT output FROM job_logs WHERE job_id=?")
                    .bind(id)
                    .fetch_optional(&app.tasks)
                    .await?;
            json!({"output":output.unwrap_or_default()})
        }
        "plugin-data" => {
            let plugin = app.plugins.get(text(&params, "id"))?;
            if !crate::plugins::config(plugin.as_ref(), &Settings::load(&app).await?)
                .enabled("_enabled")
            {
                return Err(Error::not_found("插件未启用"));
            }
            json!({"ok":true,"data":plugin.data(&app,&params,session.user.is_some()).await?})
        }
        "comments" => {
            crate::comments::list(
                &app,
                text(&params, "kind"),
                text(&params, "target").parse().unwrap_or(0),
            )
            .await?
        }
        "likes" => crate::comments::likes(&app, text(&params, "token")).await?,
        "comments-admin" => {
            session.require_admin()?;
            crate::comments::admin_list(&app, text(&params, "status")).await?
        }
        "articles" => articles::articles(&app, &params, session.user.is_some()).await?,
        "article-revisions" => {
            session.require_admin()?;
            crate::content::revisions(
                &app,
                text(&params, "id").parse().unwrap_or(0),
                params.get("revision").map(|s| s.parse().unwrap_or(0)),
                text(&params, "cursor").parse().unwrap_or(0),
            )
            .await?
        }
        _ => return Err(Error::not_found("接口不存在")),
    };
    Ok(Json(value).into_response())
}

/// 最近一次部署任务的状态映射为导出/上传/等待/完成/失败阶段，附带自动部署倒计时。
async fn deployment_status(app: &App) -> Result<Value> {
    use crate::api::row_json;
    let row = sqlx::query("SELECT id,state,cancel_requested,phase,completed,total,result,error FROM jobs WHERE kind='deploy' ORDER BY id DESC LIMIT 1")
        .fetch_optional(&app.tasks)
        .await
        .map_err(|error| crate::tasks::api_error(error.into()))?;
    let status = row.map(|row| {
        let mut job = row_json(row);
        job["cancel_requested"] = json!(job["cancel_requested"] == 1);
        job["result"] = job["result"]
            .as_str()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or(Value::Null);
        let phase = job["phase"].as_str().unwrap_or("").to_owned();
        match job["state"].as_str() {
            Some("queued" | "running") => {
                let (state, current) = if phase.starts_with("上传") {
                    ("uploading", phase.trim_start_matches("上传").trim().to_owned())
                } else if phase == "等待 Netlify 构建" {
                    ("waiting", String::new())
                } else {
                    ("exporting", String::new())
                };
                json!({
                    "state": state,
                    "files_done": job["completed"],
                    "files_total": if job["total"].is_null() { 0 } else { job["total"].as_i64().unwrap() },
                    "current": current,
                })
            }
            Some("succeeded") => json!({"state":"done","url":job["result"]["url"]}),
            Some("cancelled" | "interrupted") => {
                json!({"state":"cancelled","error":job["error"]})
            }
            _ => json!({"state":"error","error":job["error"]}),
        }
    });
    let cancelling = sqlx::query_scalar::<_, i64>(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='deploy' AND state='running' AND cancel_requested=1)",
    )
    .fetch_one(&app.tasks)
    .await
    .map_err(|error| crate::tasks::api_error(error.into()))?
        != 0;
    let pending: Option<i64> =
        sqlx::query_scalar("SELECT due_at FROM deferred WHERE key='auto-deploy'")
            .fetch_optional(&app.tasks)
            .await
            .map_err(|error| crate::tasks::api_error(error.into()))?;
    let pending = pending.map(
        |due_at| json!({"due_at": due_at, "in": (due_at - chrono::Utc::now().timestamp()).max(0)}),
    );
    Ok(json!({"status":status,"cancelling":cancelling,"pending":pending}))
}
