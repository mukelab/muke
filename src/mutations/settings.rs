//! 资料与站点设置写操作：profile、change-password、save-settings 及其校验/落盘助手。
use super::Input;
use crate::{
    app::App,
    auth::{self, Session},
    config::Settings,
    error::{Error, Result},
};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// 保存个人资料（name/bio/handle 必填限长，cover_badge 可选）。
pub(super) async fn profile(app: &App, input: &Input) -> Result<Value> {
    let mut fields = Vec::new();
    for (key, max) in [("name", 40), ("bio", 160), ("handle", 30)] {
        let value = input.string(key)?.trim();
        if value.is_empty() || value.chars().count() > max {
            return Err(Error::invalid("请完整填写资料，并遵守字数限制"));
        }
        if key == "handle"
            && !value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return Err(Error::invalid("用户名仅可包含英文字母、数字和下划线"));
        }
        fields.push((key.to_owned(), value.to_owned()));
    }
    if let Some(value) = input.value.get("cover_badge").and_then(Value::as_str) {
        fields.push((
            "cover_badge".into(),
            value.trim().chars().take(30).collect(),
        ));
    }
    store(app, fields).await?;
    Ok(json!({"ok":true}))
}

/// 修改密码：校验当前密码后更新哈希，撤销其他会话与全部设备登录。
pub(super) async fn change_password(app: &App, session: &Session, input: &Input) -> Result<Value> {
    let user = session.require_admin()?;
    let current = input.string("current")?.to_owned();
    let next = input.string("next")?.to_owned();
    if !(10..=200).contains(&next.len()) {
        return Err(Error::invalid("新密码需 10–200 位"));
    }
    let old: String = sqlx::query_scalar("SELECT password FROM users WHERE id=?")
        .bind(user)
        .fetch_one(&app.db)
        .await?;
    let permit = app
        .password_slots
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| Error::Internal(e.to_string()))?;
    let new = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if !auth::verify_password(&current, &old) {
            return Err(Error::Http(
                StatusCode::UNAUTHORIZED,
                "当前密码不正确".into(),
            ));
        }
        auth::hash_password(&next)
    })
    .await
    .map_err(|e| Error::Internal(e.to_string()))??;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("UPDATE users SET password=? WHERE id=?")
        .bind(new)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM devices WHERE user_id=?")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=? AND id<>?")
        .bind(user)
        .bind(&session.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(json!({"ok":true}))
}

/// 保存站点设置：校验后落库；关闭自动部署时取消排队中的自动任务。
pub(super) async fn save(app: &App, input: &Input) -> Result<Value> {
    let fields = validate(app, &input.value).await?;
    let cleared = fields
        .iter()
        .any(|(key, value)| key == "auto_deploy" && value == "0");
    let saved = fields.len();
    // 代理设置热更新：保存即时生效，无须重启
    let proxy_update = fields
        .iter()
        .find(|(key, _)| key == "http_proxy")
        .map(|(_, value)| value.clone());
    store(app, fields).await?;
    if let Some(value) = proxy_update {
        app.network.set_proxy(&value);
    }
    if cleared {
        // 关闭自动部署即取消排队中的自动任务
        crate::deploy::clear_pending(app)
            .await
            .map_err(crate::tasks::api_error)?;
    }
    Ok(json!({"ok":true,"saved":saved}))
}

/// 逐键写设置表（upsert），写入期间持有内容锁。
pub(super) async fn store(app: &App, fields: Vec<(String, String)>) -> Result<()> {
    let _guard = app.content_lock.write().await;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    for (key, value) in fields {
        sqlx::query("INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value").bind(key).bind(value).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// 校验设置键：数值范围、枚举取值、文本限长与 giscus/locale 格式；
/// giscus 组合不完整时拒绝保存。
pub(super) async fn validate(app: &App, input: &Value) -> Result<Vec<(String, String)>> {
    static LOCALE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[a-zA-Z]{2,3}(-[a-zA-Z0-9]{2,8})?$").unwrap());
    static REPO: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").unwrap());
    static ID: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[A-Za-z0-9_=-]+$").unwrap());
    let mut fields = Vec::new();
    for (key, value) in input.as_object().expect("validated object") {
        let string = match value {
            Value::String(value) => value.trim().to_owned(),
            Value::Number(value) => value.to_string(),
            _ => return Err(Error::invalid("设置格式无效")),
        };
        let range = match key.as_str() {
            "post_max_chars" => Some((1, 5000)),
            "post_max_images" => Some((1, 9)),
            "upload_max_mb" => Some((1, 100)),
            "article_max_bytes" => Some((1024, 20971520)),
            "thumb_size" => Some((100, 2000)),
            "thumb_quality" => Some((1, 100)),
            "avatar_size" => Some((100, 1000)),
            "reading_chars_per_minute" => Some((50, 3000)),
            "comment_rate_seconds" => Some((0, 3600)),
            "auto_deploy_debounce" => Some((1, 1440)),
            "smtp_port" => Some((1, 65535)),
            _ => None,
        };
        if let Some((min, max)) = range {
            let n = string
                .parse::<i64>()
                .map_err(|_| Error::invalid(format!("{key} 必须为整数")))?;
            if n < min || n > max {
                return Err(Error::invalid(format!("{key} 需在 {min}–{max} 之间")));
            }
        } else {
            let variants: Option<&[&str]> = match key.as_str() {
                "comment_provider" => Some(&["", "off", "giscus", "waline", "twikoo", "custom"]),
                "comment_moderation" => Some(&["", "pre"]),
                "comment_scope" => Some(&["", "article"]),
                "feed_time_style" => Some(&["", "compact", "date", "ago", "custom"]),
                "auto_deploy" | "feed_hide_time" => Some(&["0", "1"]),
                _ => None,
            };
            if let Some(variants) = variants {
                if !variants.contains(&string.as_str()) {
                    return Err(Error::invalid(format!("{key} 取值无效")));
                }
            } else {
                let limit = match key.as_str() {
                    "site_subtitle" => 40,
                    "site_tagline" => 60,
                    "site_description" => 200,
                    "date_format" | "date_format_short" => 40,
                    "cover_badge" | "feed_time_custom" => 30,
                    "smtp_host" | "smtp_user" | "notify_email" | "akismet_key" => 100,
                    "smtp_pass" | "comment_embed_url" | "giscus_repo" | "giscus_repo_id"
                    | "giscus_category_id" | "http_proxy" | "plugin_index_url" => 200,
                    "locale" => 12,
                    _ => continue,
                };
                if string.chars().count() > limit {
                    return Err(Error::invalid(format!("{key} 超出字数限制")));
                }
                if key == "smtp_pass" && string.is_empty() {
                    continue;
                }
                if key == "comment_embed_url"
                    && !string.is_empty()
                    && !string.starts_with("http://")
                    && !string.starts_with("https://")
                {
                    return Err(Error::invalid("评论嵌入地址需以 http(s):// 开头"));
                }
                if key == "plugin_index_url"
                    && !string.is_empty()
                    && !string.starts_with("http://")
                    && !string.starts_with("https://")
                {
                    return Err(Error::invalid("插件索引地址需以 http(s):// 开头"));
                }
                if key == "http_proxy"
                    && !string.is_empty()
                    && !string.starts_with("http://")
                    && !string.starts_with("https://")
                {
                    return Err(Error::invalid("代理地址需以 http(s):// 开头"));
                }
                if key == "locale" && !LOCALE.is_match(&string) {
                    return Err(Error::invalid("locale 格式不正确"));
                }
                if key.starts_with("giscus_") && !string.is_empty() {
                    let pattern = if key == "giscus_repo" { &*REPO } else { &*ID };
                    if !pattern.is_match(&string) {
                        return Err(Error::invalid("giscus 配置格式无效"));
                    }
                }
            }
        }
        fields.push((key.clone(), string));
    }
    let mut settings = Settings::load(app).await?;
    settings.0.extend(fields.clone());
    if settings.get("comment_provider") == "giscus"
        && ["giscus_repo", "giscus_repo_id", "giscus_category_id"]
            .iter()
            .any(|k| settings.get(k).is_empty())
    {
        return Err(Error::invalid("请填写 giscus 仓库、仓库 ID 和分类 ID"));
    }
    Ok(fields)
}
