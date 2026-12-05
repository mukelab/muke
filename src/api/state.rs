use super::App;
use crate::{auth::Session, config::Settings, error::Result};
use serde_json::{Value, json};

/// 未登录也可见的公开站点状态：资料、公开 options 与插件能力位。
pub async fn public_state(app: &App, settings: &Settings) -> Result<Value> {
    let profile = |key: &str, default: &str| {
        let value = settings.get(key);
        if value.is_empty() {
            settings.get(default).to_owned()
        } else {
            value.to_owned()
        }
    };
    let mut options = serde_json::Map::new();
    for key in [
        "locale",
        "cover_badge",
        "date_format",
        "date_format_short",
        "site_subtitle",
        "site_tagline",
        "site_description",
        "feed_time_style",
        "feed_time_custom",
        "feed_hide_time",
        "comment_moderation",
        "comment_scope",
        "giscus_repo",
        "giscus_repo_id",
        "giscus_category_id",
        "comment_provider",
        "comment_embed_url",
    ] {
        options.insert(key.into(), json!(settings.get(key)));
    }
    for key in [
        "post_max_chars",
        "post_max_images",
        "upload_max_mb",
        "article_max_bytes",
        "thumb_size",
        "thumb_quality",
        "avatar_size",
        "reading_chars_per_minute",
        "comment_rate_seconds",
    ] {
        options.insert(key.into(), json!(settings.number(key)));
    }
    let mut state = json!({"admin":false,"setup":false,"profile":{"name":profile("name","site_name"),"bio":profile("bio","profile_bio"),"handle":profile("handle","profile_handle"),"avatar":null,"cover":null},"options":options,"plugins":crate::plugins::public(app).await?,"capabilities":{"protocol":1,"read_only":false}});
    state["profile"]["avatar"] =
        json!(crate::media::profile_url(app, crate::media::ProfileImage::Avatar).await?);
    state["profile"]["cover"] =
        json!(crate::media::profile_url(app, crate::media::ProfileImage::Cover).await?);
    Ok(state)
}

/// 站点状态：公开部分 + 登录/管理员专属的 CSRF、版本、部署与评论设置。
pub(crate) async fn state(app: &App, session: &Session) -> Result<Value> {
    let settings = Settings::load(app).await?;
    let mut state = public_state(app, &settings).await?;
    let setup: bool = sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM users)")
        .fetch_one(&app.db)
        .await?;
    state["setup"] = json!(setup);
    state["admin"] = json!(session.user.is_some());
    state["csrf"] = json!(session.csrf);
    if session.user.is_some() {
        // 管理员可见的运行时代理：后台保存值优先，回落到配置文件；访客与静态导出不含此项
        let proxy = {
            let stored = settings.get("http_proxy");
            if stored.is_empty() {
                app.config.http_proxy.as_deref().unwrap_or("")
            } else {
                stored
            }
        };
        state["options"]["http_proxy"] = json!(proxy);
        state["capabilities"]["comment_sync"] = json!(crate::comments::sync_available(&settings));
        state["version"] = json!(env!("CARGO_PKG_VERSION"));
        state["netlify"] = json!({"site":settings.get("netlify_site"),"has_token":!settings.get("netlify_token").is_empty(),"auto_deploy":settings.enabled("auto_deploy"),"auto_deploy_debounce":settings.number("auto_deploy_debounce")});
        state["comment_settings"] = json!({"smtp_host":settings.get("smtp_host"),"smtp_port":settings.number("smtp_port"),"smtp_user":settings.get("smtp_user"),"notify_email":settings.get("notify_email"),"akismet_key":settings.get("akismet_key")});
    }
    Ok(state)
}
