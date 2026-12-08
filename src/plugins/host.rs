//! 进程插件的宿主能力表：`host_call` 按方法分发，逐项校验能力声明。
//! 插件身份取自握手输入（核心侧可信），存储等命名空间按插件隔离。

use crate::api::App;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

/// manifest 允许声明的主程序能力
pub const CAPABILITIES: &[&str] = &[
    "llm.generate",
    "llm.tools",
    "storage",
    "http.fetch",
    "content.summary",
];

fn declares(input: &Value, capability: &str) -> Result<()> {
    if !input["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == capability))
    {
        bail!("插件未声明 {capability} 能力");
    }
    Ok(())
}

fn storage_key(value: &Value) -> Result<String> {
    let key = value
        .as_str()
        .filter(|key| !key.is_empty() && key.len() <= 200)
        .context("存储键必须为 1–200 字符")?;
    Ok(key.to_owned())
}

/// 处理一条宿主调用，返回结果载荷。tools 为工具回调桥：模型请求工具时
/// 经它把调用交回插件执行（仅进程插件调用链提供）。
pub async fn call(
    app: &App,
    ctx: Option<&crate::tasks::Context>,
    input: &Value,
    method: &str,
    params: &Value,
    tools: Option<&mut dyn crate::llm::ToolBridge>,
) -> Result<Value> {
    // 只读能力（storage.get/list、http.fetch）允许无任务上下文调用——
    // data/admin/export 页面需要读取；写入与模型仍要求后台任务（可取消、可记账）
    let plugin = input["plugin"].as_str().context("插件标识缺失")?;
    match method {
        "llm.generate" => {
            let ctx = ctx.context("模型调用必须在后台任务中执行")?;
            declares(input, "llm.generate")?;
            if params.get("tools").is_some_and(Value::is_array) {
                declares(input, "llm.tools")?;
                let bridge = tools.context("当前调用方不支持工具回调")?;
                crate::llm::generate_with_tools(app, ctx, plugin, params, bridge).await
            } else {
                crate::llm::generate(app, ctx, plugin, params).await
            }
        }
        "storage.get" => {
            declares(input, "storage")?;
            let key = storage_key(&params["key"])?;
            let value: Option<String> =
                sqlx::query_scalar("SELECT value FROM plugin_storage WHERE plugin=? AND key=?")
                    .bind(plugin)
                    .bind(&key)
                    .fetch_optional(&app.db)
                    .await?;
            Ok(match value {
                Some(raw) => json!({"value": serde_json::from_str::<Value>(&raw)?}),
                None => json!({"value": null}),
            })
        }
        "storage.set" => {
            ctx.context("存储写入必须在后台任务中执行")?;
            declares(input, "storage")?;
            let key = storage_key(&params["key"])?;
            let value = params.get("value").context("缺少 value")?;
            let raw = value.to_string();
            if raw.len() > 256 * 1024 {
                bail!("存储值超过 256 KB 上限");
            }
            sqlx::query("INSERT INTO plugin_storage(plugin,key,value,updated_at) VALUES(?,?,?,?) ON CONFLICT(plugin,key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at")
                .bind(plugin)
                .bind(&key)
                .bind(&raw)
                .bind(app.config.now())
                .execute(&app.db)
                .await?;
            Ok(json!({"ok": true}))
        }
        "storage.delete" => {
            ctx.context("存储写入必须在后台任务中执行")?;
            declares(input, "storage")?;
            let key = storage_key(&params["key"])?;
            sqlx::query("DELETE FROM plugin_storage WHERE plugin=? AND key=?")
                .bind(plugin)
                .bind(&key)
                .execute(&app.db)
                .await?;
            Ok(json!({"ok": true}))
        }
        "storage.list" => {
            declares(input, "storage")?;
            let prefix = params["prefix"].as_str().unwrap_or("");
            let limit = params["limit"].as_i64().unwrap_or(100).clamp(1, 200);
            let pattern = format!("{prefix}%");
            let rows: Vec<(String, String)> = sqlx::query_as(
                "SELECT key,value FROM plugin_storage WHERE plugin=? AND key LIKE ? ORDER BY key LIMIT ?",
            )
            .bind(plugin)
            .bind(&pattern)
            .bind(limit)
            .fetch_all(&app.db)
            .await?;
            Ok(json!({"items": rows.into_iter().map(|(key, raw)| json!({
                "key": key,
                "value": serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null),
            })).collect::<Vec<_>>()}))
        }
        "content.summary" => {
            declares(input, "content.summary")?;
            ctx.context("内容写入必须在后台任务中执行")?;
            let article = params["article"].as_i64().context("缺少文章 ID")?;
            let summary = params["summary"].as_str().context("缺少摘要文本")?;
            if summary.chars().count() > 200 {
                bail!("摘要超过 200 字上限");
            }
            let updated = sqlx::query("UPDATE articles SET summary=? WHERE id=? AND draft=0")
                .bind(summary.trim())
                .bind(article)
                .execute(&app.db)
                .await?
                .rows_affected();
            if updated == 0 {
                bail!("文章不存在或为草稿");
            }
            Ok(json!({"ok": true}))
        }
        "http.fetch" => {
            declares(input, "http.fetch")?;
            let url = params["url"].as_str().context("缺少 url")?;
            let referer = params["referer"].as_str();
            let mut headers: Vec<(String, String)> = Vec::new();
            for (name, value) in params["headers"].as_object().into_iter().flatten() {
                if name.eq_ignore_ascii_case("host") || name.eq_ignore_ascii_case("content-length")
                {
                    continue;
                }
                if headers.len() >= 16
                    || name.len() > 64
                    || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    bail!("请求头名称无效");
                }
                headers.push((
                    name.clone(),
                    value
                        .as_str()
                        .context("请求头值必须为文本")?
                        .chars()
                        .take(500)
                        .collect(),
                ));
            }
            let config = crate::plugins::config_of(app, plugin).await?;
            let (status, body) = app
                .network
                .via_proxy(config.enabled("_use_proxy"))
                .request(
                    url,
                    "GET",
                    &headers,
                    None,
                    referer,
                    std::time::Duration::from_secs(20),
                    // 允许内网：插件的典型目标是本机/内网服务（如 RSSHub），与 feed_url 语义一致；
                    // 出站仍受能力声明与安装信任约束
                    true,
                    4 * 1024 * 1024,
                    ctx.map(|ctx| &ctx.stop).unwrap_or(&app.shutdown),
                )
                .await?;
            Ok(json!({"status": status, "body": String::from_utf8_lossy(&body).into_owned()}))
        }
        _ => bail!("主程序能力不存在"),
    }
}
