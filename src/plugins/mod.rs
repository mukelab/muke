#[path = "../../plugins/dms/backend/mod.rs"]
mod dms;
#[path = "../../plugins/douban/backend/mod.rs"]
mod douban;
mod feed;
mod host;
mod import;
pub mod install;
mod process;
pub mod records;
mod registry;
mod remote;
pub use registry::Registry;
#[path = "../../plugins/rss/backend/mod.rs"]
mod rss;
#[path = "../../plugins/wallpapers/backend/mod.rs"]
mod wallpapers;
#[path = "../../plugins/weibo/backend/mod.rs"]
mod weibo;

use crate::{
    api::App,
    config::Settings,
    error::{Error, Result},
    tasks,
};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::Arc,
};

pub struct ExportSnapshot {
    pub data: Value,
    pub references: Vec<String>,
}

#[async_trait]
pub trait Plugin: Sync + Send {
    fn manifest(&self) -> &Value;
    fn id(&self) -> &str;
    fn installation(&self) -> Option<&Value> {
        None
    }
    fn frontend_directory(&self, root: &std::path::Path) -> PathBuf {
        root.join(self.id()).join("frontend")
    }
    async fn migrate(&self, _app: &App) -> anyhow::Result<()> {
        Ok(())
    }
    async fn data(
        &self,
        _app: &App,
        _params: &HashMap<String, String>,
        _admin: bool,
    ) -> Result<Value> {
        Err(Error::not_found("插件没有独立数据接口"))
    }
    async fn admin(&self, _app: &App, _input: Value) -> Result<Value> {
        Err(Error::invalid("插件不支持此管理操作"))
    }
    async fn upload(
        &self,
        _app: &App,
        _input: Value,
        _files: Vec<crate::media::Upload>,
    ) -> Result<Value> {
        Err(Error::invalid("插件不支持上传"))
    }
    async fn sync(&self, app: &App, ctx: &tasks::Context, params: Value) -> anyhow::Result<Value>;
    async fn config_changed(
        &self,
        _tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        _config: &Settings,
    ) -> Result<()> {
        Ok(())
    }
    async fn resolve_ref(&self, _app: &App, _reference: &str) -> Result<Option<Value>> {
        Ok(None)
    }
    async fn image(
        &self,
        _app: &App,
        _params: &HashMap<String, String>,
    ) -> Result<Option<axum::response::Response>> {
        Ok(None)
    }
    fn interval(&self, config: &Settings) -> i64 {
        config.number("sync_minutes") * 60
    }
    async fn references(&self, _app: &App, _reference: &str) -> Result<bool> {
        Ok(false)
    }
    async fn delete_media(&self, _app: &App, _reference: &str) -> Result<()> {
        Ok(())
    }
    async fn export_snapshot(&self, _app: &App) -> Result<Option<ExportSnapshot>> {
        Ok(None)
    }
    /// 完整备份时随库打包的资源目录（键 → 目录），恢复时写回设置表。
    async fn backup_paths(&self, _app: &App) -> Result<Vec<(String, PathBuf)>> {
        Ok(Vec::new())
    }
    fn export_data(
        &self,
        _data: &Value,
        _posts: &[Value],
        _media: &BTreeMap<String, Value>,
    ) -> Value {
        Value::Null
    }
    fn export_page(&self, _data: &Value) -> Option<String> {
        None
    }
    fn render_post(&self, _post: &Value) -> Option<String> {
        None
    }
    async fn export_source(&self, _app: &App, _reference: &str) -> Result<Option<PathBuf>> {
        Ok(None)
    }
    async fn thumbnail(&self, _app: &App, _reference: &str) -> Option<PathBuf> {
        None
    }
    fn post_refs(&self, _meta: &Value) -> Vec<String> {
        Vec::new()
    }
    async fn posts_purged(
        &self,
        _tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    ) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
}

pub fn mutation_guard(app: &App, id: &str) -> Result<tokio::sync::OwnedMutexGuard<()>> {
    app.plugins.mutation_guard(id)
}

pub fn frontend_directories(registry: &Registry, root: &std::path::Path) -> Vec<(String, PathBuf)> {
    registry
        .all()
        .into_iter()
        .filter(|plugin| plugin.manifest().get("frontend").is_some())
        .map(|plugin| (plugin.id().to_owned(), plugin.frontend_directory(root)))
        .collect()
}

pub fn assets(router: axum::Router<App>) -> axum::Router<App> {
    router.route("/plugins/{id}/{*path}", axum::routing::get(asset))
}

async fn asset(
    axum::extract::State(app): axum::extract::State<App>,
    axum::extract::Path((id, _)): axum::extract::Path<(String, String)>,
    mut request: axum::extract::Request,
) -> Result<axum::response::Response> {
    use axum::response::IntoResponse;
    let plugin = app.plugins.get(&id)?;
    if plugin.manifest().get("frontend").is_none() {
        return Err(Error::not_found("插件没有前端资源"));
    }
    let root = app
        .config
        .frontend
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .join("plugins");
    let path = request.uri().path().splitn(4, '/').nth(3).unwrap_or("");
    *request.uri_mut() = format!("/{path}")
        .parse()
        .map_err(|_| Error::invalid("资源路径无效"))?;
    Ok(
        tower_http::services::ServeDir::new(plugin.frontend_directory(&root))
            .try_call(request)
            .await
            .map_err(|error| Error::Internal(error.to_string()))?
            .into_response(),
    )
}
pub async fn migrate(app: &App) -> anyhow::Result<()> {
    install::load(app).await?;
    for plugin in app.plugins.all() {
        plugin.migrate(app).await?;
    }
    import::recover(app).await?;
    Ok(())
}
fn setting_key(plugin: &dyn Plugin, key: &str) -> String {
    plugin.manifest()["setting_keys"][key]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("plugin:{}:{key}", plugin.id()))
}
pub fn config(plugin: &dyn Plugin, settings: &Settings) -> Settings {
    let mut values = std::collections::BTreeMap::new();
    values.insert(
        "_enabled".into(),
        settings.get(&setting_key(plugin, "enabled")).into(),
    );
    // 通用插件开关：出站请求是否经全局代理（默认关闭）
    let use_proxy = settings.get(&setting_key(plugin, "use_proxy"));
    values.insert(
        "_use_proxy".into(),
        if use_proxy.is_empty() {
            "0".into()
        } else {
            use_proxy.into()
        },
    );
    // 通用插件限额：每日模型 token 上限（0 = 不限）
    let quota = settings.get(&setting_key(plugin, "llm_daily_tokens"));
    values.insert(
        "_llm_daily_tokens".into(),
        if quota.is_empty() {
            "0".into()
        } else {
            quota.into()
        },
    );
    for field in plugin.manifest()["fields"]
        .as_array()
        .expect("plugin fields")
    {
        let key = field["key"].as_str().unwrap();
        let value = settings.get(&setting_key(plugin, key));
        values.insert(
            key.into(),
            if value.is_empty() {
                field["default"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        field
                            .get("default")
                            .map(Value::to_string)
                            .unwrap_or_default()
                    })
            } else {
                value.into()
            },
        );
    }
    Settings(values)
}
pub async fn public(app: &App) -> Result<Value> {
    let settings = Settings::load(app).await?;
    let mut values = serde_json::Map::new();
    for plugin in app.plugins.all() {
        let manifest = plugin.manifest();
        let enabled = config(plugin.as_ref(), &settings).enabled("_enabled");
        let mut item = json!({"name":manifest["name"],"color":manifest["label_color"]});
        if manifest["post_images_full"] == true {
            item["full_images"] = json!(true);
        }
        for asset in ["module", "style"] {
            if let Some(file) = manifest["frontend"][asset].as_str() {
                item[asset] = json!(format!("/plugins/{}/{file}", plugin.id()));
            }
        }
        if enabled
            && manifest.get("page").is_some()
            && manifest["page_setting"]
                .as_str()
                .is_none_or(|key| !config(plugin.as_ref(), &settings).get(key).is_empty())
        {
            item["page"] = manifest["page"].clone();
        }
        values.insert(plugin.id().into(), item);
    }
    Ok(Value::Object(values))
}
pub async fn hidden_sources(app: &App) -> Result<Vec<String>> {
    let settings = Settings::load(app).await?;
    Ok(app
        .plugins
        .all()
        .into_iter()
        .filter_map(|plugin| {
            let config = config(plugin.as_ref(), &settings);
            plugin.manifest()["timeline_field"]
                .as_str()
                .filter(|field| config.enabled("_enabled") && !config.enabled(field))
                .map(|_| plugin.id().to_owned())
        })
        .collect())
}
pub async fn admin_list(app: &App) -> Result<Value> {
    let settings = Settings::load(app).await?;
    let mut result = Vec::new();
    for plugin in app.plugins.all() {
        let config = config(plugin.as_ref(), &settings);
        let mut item = plugin.manifest().clone();
        if let Some(installation) = plugin.installation() {
            item["installation"] = installation.clone();
        }
        for field in item["fields"].as_array_mut().unwrap() {
            field["value"] = json!(config.get(field["key"].as_str().unwrap()));
        }
        // 核心注入的通用字段：与插件自定义字段同构渲染，保存走同一入口
        item["fields"].as_array_mut().unwrap().push(json!({
            "key": "_use_proxy",
            "label": "经代理访问",
            "type": "select",
            "options": {"0": "关闭（默认）", "1": "开启"},
            "hint": "开启后此插件的订阅与图片抓取经由站点设置中的 HTTP 代理；需先配置全局代理",
            "generic": true,
            "value": config.get("_use_proxy"),
        }));
        item["fields"].as_array_mut().unwrap().push(json!({
            "key": "_llm_daily_tokens",
            "label": "每日模型 token 上限",
            "type": "number",
            "min": 0,
            "max": 100_000_000,
            "hint": "该插件每日可消耗的模型 token 总量（输入+输出）；0 表示不限",
            "generic": true,
            "value": config.get("_llm_daily_tokens"),
        }));
        let prefix = format!("plugin:{}:", plugin.id());
        item["enabled"] = json!(config.enabled("_enabled"));
        item["post_count"] = json!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM posts WHERE source=?")
                .bind(plugin.id())
                .fetch_one(&app.db)
                .await?
        );
        item["last_sync"] = json!(settings.number(&format!("{prefix}last_sync")));
        item["last_error"] = json!(settings.get(&format!("{prefix}last_error")));
        item["removed"] = json!(settings.enabled(&format!("{prefix}removed")));
        result.push(item);
    }
    Ok(json!({"plugins":result}))
}
pub async fn save(app: &App, input: &Value) -> Result<Value> {
    let plugin = app.plugins.get(input["id"].as_str().unwrap_or(""))?;
    // 保存配置不等待插件任务：设置写入与联动都在事务内，由数据库串行化；
    // 移除/清空等破坏性操作仍持门闸即时冲突
    let mut changes = Vec::new();
    let mut values = input["values"].as_object().cloned().unwrap_or_default();
    if input["enabled"] == 1 || input["enabled"] == true {
        for (key, value) in config(plugin.as_ref(), &Settings::load(app).await?).0 {
            values.entry(key).or_insert(json!(value));
        }
    }
    for field in plugin.manifest()["fields"].as_array().unwrap() {
        let key = field["key"].as_str().unwrap();
        let Some(value) = values.get(key) else {
            continue;
        };
        let raw = match value {
            Value::String(s) => s.trim().to_owned(),
            Value::Number(n) => n.to_string(),
            _ => return Err(Error::invalid("插件设置格式无效")),
        };
        if field["required"] == true && raw.is_empty() {
            return Err(Error::invalid(format!(
                "{} 不能为空",
                field["label"].as_str().unwrap_or(key)
            )));
        }
        if !raw.is_empty()
            && let Some(pattern) = field["pattern"].as_str()
            && !regex::Regex::new(pattern)
                .expect("shipped plugin pattern")
                .is_match(&raw)
        {
            return Err(Error::invalid(format!(
                "{} 格式无效",
                field["label"].as_str().unwrap_or(key)
            )));
        }
        match field["type"].as_str().unwrap_or("text") {
            "number" => {
                let number = raw
                    .parse::<i64>()
                    .map_err(|_| Error::invalid("插件设置必须为整数"))?;
                if number < field["min"].as_i64().unwrap()
                    || number > field["max"].as_i64().unwrap()
                {
                    return Err(Error::invalid("插件设置超出范围"));
                }
            }
            "select" => {
                let options = &field["options"];
                if !(options.get(&raw).is_some()
                    || options
                        .as_array()
                        .is_some_and(|a| raw.parse::<usize>().is_ok_and(|n| n < a.len())))
                {
                    return Err(Error::invalid("插件选项无效"));
                }
            }
            _ => {
                if raw.chars().count() > field["max"].as_u64().unwrap_or(200) as usize {
                    return Err(Error::invalid("插件设置过长"));
                }
            }
        }
        changes.push((setting_key(plugin.as_ref(), key), raw));
    }
    // 通用字段 _use_proxy：开启时必须已配置全局代理（后台设置或配置文件）
    if let Some(value) = values.get("_use_proxy") {
        let raw = match value {
            Value::String(s) => s.trim().to_owned(),
            Value::Number(n) => n.to_string(),
            _ => return Err(Error::invalid("插件设置格式无效")),
        };
        let raw = if raw.is_empty() { "0".to_owned() } else { raw };
        if !matches!(raw.as_str(), "0" | "1") {
            return Err(Error::invalid("代理开关取值无效"));
        }
        if raw == "1" {
            let settings = Settings::load(app).await?;
            let configured = !settings.get("http_proxy").is_empty()
                || app
                    .config
                    .http_proxy
                    .as_deref()
                    .is_some_and(|value| !value.is_empty());
            if !configured {
                return Err(Error::invalid("请先在「站点参数 → 网络」中配置 HTTP 代理"));
            }
        }
        changes.push((setting_key(plugin.as_ref(), "use_proxy"), raw));
    }
    // 通用字段 _llm_daily_tokens：每日模型 token 限额（0 = 不限）
    if let Some(value) = values.get("_llm_daily_tokens") {
        let raw = match value {
            Value::String(s) => s.trim().to_owned(),
            Value::Number(n) => n.to_string(),
            _ => return Err(Error::invalid("插件设置格式无效")),
        };
        let quota = if raw.is_empty() {
            0
        } else {
            raw.parse::<i64>()
                .map_err(|_| Error::invalid("每日模型限额必须为整数"))?
        };
        if !(0..=100_000_000).contains(&quota) {
            return Err(Error::invalid("每日模型限额需在 0–100000000 之间"));
        }
        changes.push((
            setting_key(plugin.as_ref(), "llm_daily_tokens"),
            quota.to_string(),
        ));
    }
    if let Some(enabled) = input.get("enabled") {
        changes.push((
            setting_key(plugin.as_ref(), "enabled"),
            if enabled == 1 || enabled == true {
                "1"
            } else {
                "0"
            }
            .into(),
        ));
    }
    let _guard = app.content_lock.write().await;
    let mut settings = Settings::load(app).await?;
    settings.0.extend(changes.iter().cloned());
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    for (key, value) in changes {
        sqlx::query("INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value").bind(key).bind(value).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM settings WHERE key=?")
        .bind(format!("plugin:{}:removed", plugin.id()))
        .execute(&mut *tx)
        .await?;
    plugin
        .config_changed(&mut tx, &config(plugin.as_ref(), &settings))
        .await?;
    tx.commit().await?;
    Ok(json!({"ok":true}))
}
/// 按插件 ID 取其生效配置（含通用开关），供宿主能力表使用。
pub async fn config_of(app: &App, id: &str) -> Result<Settings> {
    let plugin = app.plugins.get(id)?;
    Ok(config(plugin.as_ref(), &Settings::load(app).await?))
}

/// 事件订阅投递：声明了 `events` 的已启用插件，按各自游标批量补投新事件。
/// 以 PluginSync 任务执行（复用排队/取消/失败语义）；成功后由插件侧推进游标，
/// 失败不推进即下轮重投。只投内容资源，避免任务事件自激励循环。
pub async fn dispatch_events(app: &App) -> Result<()> {
    let settings = Settings::load(app).await?;
    for plugin in app.plugins.all() {
        if plugin.installation().is_none() {
            continue;
        }
        let Some(resources) = plugin.manifest()["events"].as_array() else {
            continue;
        };
        if resources.is_empty() {
            continue;
        }
        if !config(plugin.as_ref(), &settings).enabled("_enabled") {
            continue;
        }
        let cursor_key = format!("plugin:{}:events_cursor", plugin.id());
        let cursor = settings.number(&cursor_key);
        // 投递节流：该插件已有排队/执行中的任务则等待；最近一次失败未满 60 秒则退避，
        // 避免故障插件（如模型接口异常）造成每 5 秒一次的任务风暴打爆上游
        let active: i64 = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE resource=? AND state IN ('queued','running'))",
        )
        .bind(format!("plugin:{}", plugin.id()))
        .fetch_one(&app.tasks)
        .await
        .unwrap_or(0);
        if active != 0 {
            continue;
        }
        let recent_failure: Option<String> = sqlx::query_scalar(
            "SELECT error FROM jobs WHERE resource=? AND state='failed' ORDER BY id DESC LIMIT 1",
        )
        .bind(format!("plugin:{}", plugin.id()))
        .fetch_optional(&app.tasks)
        .await
        .ok()
        .flatten();
        if let Some(error) = recent_failure
            && error.contains("插件执行失败")
        {
            // 简易退避：游标未推进说明上轮失败，跳过本轮调度；
            // 下次成功（手动同步等）后自然恢复
            let last_finished: Option<String> = sqlx::query_scalar(
                "SELECT finished_at FROM jobs WHERE resource=? AND state='failed' ORDER BY id DESC LIMIT 1",
            )
            .bind(format!("plugin:{}", plugin.id()))
            .fetch_optional(&app.tasks)
            .await
            .ok()
            .flatten();
            if let Some(finished) = last_finished {
                if let Ok(moment) =
                    chrono::NaiveDateTime::parse_from_str(&finished, "%Y-%m-%d %H:%M:%S")
                    && (chrono::Utc::now().timestamp() - moment.and_utc().timestamp()) < 60
                {
                    continue;
                }
            }
        }
        let names: Vec<String> = resources
            .iter()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect();
        let rows: Vec<(i64, String, String, String, String)> = sqlx::query_as(
            "SELECT id,resource,resource_id,operation,created_at FROM events WHERE id>? AND resource IN (SELECT value FROM json_each(?)) ORDER BY id LIMIT 200",
        )
        .bind(cursor)
        .bind(json!(names).to_string())
        .fetch_all(&app.db)
        .await?;
        let Some(last) = rows.last().map(|row| row.0) else {
            continue;
        };
        let mut events: Vec<Value> = Vec::with_capacity(rows.len());
        for (id, resource, resource_id, operation, created_at) in rows {
            let mut event = json!({"id": id, "resource": resource, "resource_id": resource_id, "operation": operation, "created_at": created_at});
            // 事件附带最小内容快照（500 字截断），插件无须再回查站点内容
            if let Ok(Some(snapshot)) = event_snapshot(app, &resource, &resource_id).await {
                event["snapshot"] = snapshot;
            }
            events.push(event);
        }
        let id = plugin.id().to_owned();
        crate::tasks::submit(
            &app.tasks,
            &crate::tasks::Task::PluginSync {
                plugin: id,
                params: json!({"events": events, "cursor": last}),
            },
        )
        .await
        .map_err(crate::tasks::api_error)?;
    }
    Ok(())
}

/// 事件快照：按资源取白名单字段（正文截 500 字）。删除事件或行已不存在时为空。
async fn event_snapshot(app: &App, resource: &str, id: &str) -> Result<Option<Value>> {
    let Ok(id) = id.parse::<i64>() else {
        return Ok(None);
    };
    let row: Option<(String,)> = match resource {
        "posts" => sqlx::query_as("SELECT content FROM posts WHERE id=?").bind(id),
        "articles" => sqlx::query_as("SELECT title FROM articles WHERE id=?").bind(id),
        "comments" => {
            sqlx::query_as("SELECT author||'：'||content FROM comments WHERE id=?").bind(id)
        }
        _ => return Ok(None),
    }
    .fetch_optional(&app.db)
    .await?;
    Ok(row.map(|(text,)| json!({"text": text.chars().take(500).collect::<String>()})))
}

pub async fn enabled(app: &App, id: &str) -> Result<Arc<dyn Plugin>> {
    let plugin = app.plugins.get(id)?;
    if !config(plugin.as_ref(), &Settings::load(app).await?).enabled("_enabled") {
        return Err(Error::invalid("插件未启用"));
    }
    Ok(plugin)
}
pub async fn enqueue(app: &App, id: &str, params: Value) -> Result<Value> {
    enabled(app, id).await?;
    let task = tasks::Task::PluginSync {
        plugin: id.into(),
        params,
    };
    let id = tasks::submit(&app.tasks, &task)
        .await
        .map_err(tasks::api_error)?;
    Ok(json!({"ok":true,"task_id":id}))
}
pub async fn run(
    app: &App,
    ctx: &tasks::Context,
    id: &str,
    params: Value,
) -> anyhow::Result<Value> {
    let gate = app.plugins.gate(id)?;
    let _operation = tokio::select! {_=ctx.stop.cancelled()=>anyhow::bail!("任务已取消"), guard=gate.lock_owned()=>guard};
    let plugin = enabled(app, id).await?;
    let result = plugin.sync(app, ctx, params).await;
    let _guard = app.content_lock.write().await;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    for (key, value) in [
        ("last_sync", chrono::Utc::now().timestamp().to_string()),
        (
            "last_error",
            result
                .as_ref()
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default(),
        ),
    ] {
        sqlx::query("INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value").bind(format!("plugin:{id}:{key}")).bind(value).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    result
}
pub async fn schedules(app: &App) -> Result<Vec<tasks::Schedule>> {
    let settings = Settings::load(app).await?;
    Ok(app
        .plugins
        .all()
        .into_iter()
        .filter_map(|plugin| {
            let config = config(plugin.as_ref(), &settings);
            (config.enabled("_enabled") && plugin.interval(&config) > 0).then(|| tasks::Schedule {
                key: format!("plugin:{}", plugin.id()),
                task: tasks::Task::PluginSync {
                    plugin: plugin.id().into(),
                    params: json!({"all":false,"scheduled":true}),
                },
                interval: plugin.interval(&config),
            })
        })
        .collect())
}
pub async fn resolve_ref(app: &App, reference: &str) -> Result<Option<Value>> {
    for plugin in app.plugins.all() {
        if let Some(value) = plugin.resolve_ref(app, reference).await? {
            return Ok(Some(value));
        }
    }
    Ok(None)
}
pub async fn image(
    app: &App,
    params: &HashMap<String, String>,
) -> Result<Option<axum::response::Response>> {
    for plugin in app.plugins.all() {
        if let Some(response) = plugin.image(app, params).await? {
            return Ok(Some(response));
        }
    }
    Ok(None)
}
pub async fn export_snapshots(app: &App) -> Result<BTreeMap<String, ExportSnapshot>> {
    let settings = Settings::load(app).await?;
    let mut snapshots = BTreeMap::new();
    for plugin in app.plugins.all() {
        if config(plugin.as_ref(), &settings).enabled("_enabled")
            && let Some(snapshot) = plugin.export_snapshot(app).await?
        {
            snapshots.insert(plugin.id().into(), snapshot);
        }
    }
    Ok(snapshots)
}

/// 所有插件声明的备份资源目录（插件 ID，设置键，目录）。
pub async fn backup_paths(app: &App) -> Result<Vec<(String, String, PathBuf)>> {
    let mut paths = Vec::new();
    for plugin in app.plugins.all() {
        for (key, directory) in plugin.backup_paths(app).await? {
            paths.push((plugin.id().to_owned(), key, directory));
        }
    }
    Ok(paths)
}

pub fn export_data(
    registry: &Registry,
    snapshots: &BTreeMap<String, ExportSnapshot>,
    posts: &[Value],
    media: &BTreeMap<String, Value>,
) -> (Value, Value) {
    let mut items = serde_json::Map::new();
    let mut metadata = serde_json::Map::new();
    for plugin in registry.all() {
        if let Some(snapshot) = snapshots.get(plugin.id()) {
            let data = plugin.export_data(&snapshot.data, posts, media);
            items.insert(
                plugin.id().into(),
                data.get("items").cloned().unwrap_or(Value::Null),
            );
            metadata.insert(
                plugin.id().into(),
                data.get("meta").cloned().unwrap_or(Value::Null),
            );
        }
    }
    (Value::Object(items), Value::Object(metadata))
}

pub async fn export_source(app: &App, reference: &str) -> Result<Option<PathBuf>> {
    for plugin in app.plugins.all() {
        if let Some(path) = plugin.export_source(app, reference).await? {
            return Ok(Some(path));
        }
    }
    Ok(None)
}
pub async fn references(app: &App, reference: &str) -> Result<bool> {
    for plugin in app.plugins.all() {
        if plugin.references(app, reference).await? {
            return Ok(true);
        }
    }
    Ok(false)
}
pub async fn delete_media(app: &App, reference: &str) -> Result<()> {
    for plugin in app.plugins.all() {
        plugin.delete_media(app, reference).await?;
    }
    Ok(())
}
pub async fn thumbnail(app: &App, reference: &str) -> Option<PathBuf> {
    for plugin in app.plugins.all() {
        if let Some(path) = plugin.thumbnail(app, reference).await {
            return Some(path);
        }
    }
    None
}

pub fn post_refs(registry: &Registry, source: &str, meta: &str) -> Vec<String> {
    match (registry.get(source), serde_json::from_str::<Value>(meta)) {
        (Ok(plugin), Ok(meta)) => plugin.post_refs(&meta),
        _ => Vec::new(),
    }
}

pub async fn remove(app: &App, input: &Value, uninstall: bool) -> Result<Value> {
    let plugin = app.plugins.get(input["id"].as_str().unwrap_or(""))?;
    let id = plugin.id();
    let _operation = mutation_guard(app, id)?;
    let _content = app.content_lock.write().await;
    let purge = !uninstall || input["purge"] == 1 || input["purge"] == true;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let mut refs = Vec::new();
    let mut deleted = 0;
    if purge {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT images,meta FROM posts WHERE source=?")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;
        deleted = rows.len();
        for (images, meta) in rows {
            refs.extend(serde_json::from_str::<Vec<String>>(&images).unwrap_or_default());
            refs.extend(post_refs(&app.plugins, id, &meta));
        }
        sqlx::query("DELETE FROM comments WHERE kind='post' AND target_id IN (SELECT id FROM posts WHERE source=?)").bind(id).execute(&mut *tx).await?;
        sqlx::query(
            "DELETE FROM post_likes WHERE post_id IN (SELECT id FROM posts WHERE source=?)",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM posts WHERE source=?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        refs.extend(plugin.posts_purged(&mut tx).await?);
    }
    sqlx::query("DELETE FROM plugin_tombstones WHERE plugin=?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if uninstall {
        let prefix = format!("plugin:{id}:");
        sqlx::query("DELETE FROM settings WHERE substr(key,1,?)=?")
            .bind(prefix.len() as i64)
            .bind(&prefix)
            .execute(&mut *tx)
            .await?;
        // 卸载即清空插件命名空间存储，与设置清理语义一致
        sqlx::query("DELETE FROM plugin_storage WHERE plugin=?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for (key, value) in [("enabled", "0"), ("removed", "1")] {
            sqlx::query("INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
                .bind(setting_key(plugin.as_ref(),key))
                .bind(value)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    refs.sort();
    refs.dedup();
    let mut files = 0;
    for reference in refs {
        let path = reference
            .strip_prefix("up:")
            .filter(|name| crate::api::upload_name(name))
            .map(|name| app.data.join("uploads").join(name));
        let existed = path.as_ref().is_some_and(|p| p.is_file());
        crate::media::delete_unused(app, &reference).await?;
        if existed && path.is_some_and(|p| !p.exists()) {
            files += 1;
        }
    }
    Ok(json!({"ok":true,"purged":purge,"deleted":deleted,"deleted_files":files}))
}
