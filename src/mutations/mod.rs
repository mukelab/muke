//! 旧式 `/api?action=…` 写端点。Input 负责解析 JSON/多部分表单；
//! 按资源划分的处理器在子模块，这里只保留派发与一次性委派。
mod backup;
mod deployment;
mod plugins;
mod settings;
mod tasks;

pub use backup::backup_export;

use crate::{
    app::App,
    auth::{self, Session},
    config::Settings,
    content,
    error::{Error, Result},
    media,
};
use axum::{
    Json,
    extract::{Extension, FromRequest, Multipart, Query, Request, State},
    http::header,
    response::{IntoResponse, Response},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;

struct Input {
    value: Value,
    files: Vec<media::Upload>,
}
impl Input {
    async fn read(request: Request, app: &App, action: &str) -> Result<Self> {
        if request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|s| s.to_str().ok())
            .is_some_and(|s| s.starts_with("multipart/form-data"))
        {
            let mut multipart = Multipart::from_request(request, app)
                .await
                .map_err(|_| Error::invalid("上传表单无效"))?;
            let mut fields = serde_json::Map::new();
            let mut files = Vec::new();
            while let Some(field) = multipart
                .next_field()
                .await
                .map_err(|_| Error::invalid("上传表单无效或内容过大"))?
            {
                let name = field.name().unwrap_or("").to_owned();
                let filename = field.file_name().map(str::to_owned);
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|_| Error::invalid("上传失败或文件过大"))?;
                if let Some(filename) = filename {
                    files.push(media::Upload {
                        name: filename,
                        field: name,
                        bytes: bytes.to_vec(),
                    });
                } else {
                    let text = String::from_utf8(bytes.to_vec())
                        .map_err(|_| Error::invalid("表单编码无效"))?;
                    fields.insert(name, Value::String(text));
                }
            }
            for key in ["id", "draft", "revision", "pinned"] {
                if key == "id" && action == "plugin-admin" {
                    continue;
                }
                if let Some(Value::String(text)) = fields.get(key) {
                    fields.insert(
                        key.into(),
                        json!(
                            text.parse::<i64>()
                                .map_err(|_| Error::invalid("数字字段无效"))?
                        ),
                    );
                }
            }
            if let Some(Value::String(text)) = fields.get("keep") {
                fields.insert(
                    "keep".into(),
                    serde_json::from_str(text).map_err(|_| Error::invalid("图片列表无效"))?,
                );
            }
            Ok(Self {
                value: Value::Object(fields),
                files,
            })
        } else {
            let Json(value) = Json::<Value>::from_request(request, app)
                .await
                .map_err(|_| Error::invalid("请求 JSON 无效或内容过大"))?;
            if !value.is_object() {
                return Err(Error::invalid("请求必须是 JSON 对象"));
            }
            Ok(Self {
                value,
                files: Vec::new(),
            })
        }
    }
    fn decode<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_value(self.value.clone())
            .map_err(|e| Error::invalid(format!("请求字段无效：{e}")))
    }
    fn id(&self, key: &str) -> Result<i64> {
        self.value
            .get(key)
            .and_then(Value::as_i64)
            .ok_or_else(|| Error::invalid(format!("{key} 必须为整数")))
    }
    fn string(&self, key: &str) -> Result<&str> {
        self.value
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| Error::invalid(format!("{key} 必须为文本")))
    }
    fn upload(&self, key: &str) -> Result<&[u8]> {
        self.files
            .iter()
            .find(|file| file.field == key)
            .map(|file| file.bytes.as_slice())
            .ok_or_else(|| Error::invalid("请选择图片"))
    }
}

pub async fn post(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(params): Query<HashMap<String, String>>,
    request: Request,
) -> Result<Response> {
    let peer = auth::peer(&request)?;
    let action = params.get("action").map(String::as_str).unwrap_or("");
    let user_agent = request
        .headers()
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let host = request
        .headers()
        .get(axum::http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    if !matches!(action, "setup" | "login" | "logout" | "comment" | "like") {
        session.require_admin()?;
    }
    let parameters = request.extensions().get::<crate::v1::Parameters>().cloned();
    let mut input = Input::read(request, &app, action).await?;
    if let Some(parameters) = parameters {
        input.value.as_object_mut().unwrap().extend(parameters.0);
    }
    match action {
        "setup" | "login" => {
            return auth::authenticate(&app, &session, peer, input.decode()?, action == "setup")
                .await;
        }
        "logout" => return auth::logout(&app, &session).await,
        _ => {}
    }
    let parameters_id = input.value["id"].as_str().map(str::to_owned);
    let result = match action {
        "save-avatar" => {
            media::save_profile(&app, media::ProfileImage::Avatar, input.upload("avatar")?).await?
        }
        "save-cover" => {
            media::save_profile(&app, media::ProfileImage::Cover, input.upload("cover")?).await?
        }
        "remove-avatar" => media::remove_profile(&app, media::ProfileImage::Avatar).await?,
        "remove-cover" => media::remove_profile(&app, media::ProfileImage::Cover).await?,
        "cancel-task" => {
            json!({"ok":true,"cancelled":crate::tasks::cancel(&app.tasks,input.id("id")?).await.map_err(crate::tasks::api_error)?})
        }
        "export" => tasks::submit_export(&app).await?,
        "sync-comments" => tasks::submit_comment_sync(&app).await?,
        "netlify-save" => deployment::netlify_save(&app, &input).await?,
        "netlify-deploy" => deployment::deploy(&app).await?,
        "cancel-deploy" => deployment::cancel(&app).await?,
        "backup-import" => backup::import(&app, input.decode()?).await?,
        "save-backup-settings" => backup::save_settings(&app, &input).await?,
        "install-plugin" | "discover-plugins" => {
            plugins::install(&app, action == "discover-plugins", &input).await?
        }
        "save-llm-profile" => crate::llm::save(&app, &input.value).await?,
        "test-llm-profile" => crate::llm::test(&app, &input.value).await?,
        "delete-llm-profile" => crate::llm::remove(&app, input.id("id")?).await?,
        "save-plugin" => crate::plugins::save(&app, &input.value).await?,
        "remove-plugin" => crate::plugins::remove(&app, &input.value, true).await?,
        "purge-plugin-posts" => crate::plugins::remove(&app, &input.value, false).await?,
        "sync-plugin" => plugins::sync(&app, &input).await?,
        "plugin-records" => crate::plugins::records::manage(&app, &input.value).await?,
        "plugin-admin" => plugins::admin(&app, &input).await?,
        "comment" => {
            crate::comments::submit(&app, peer, &user_agent, &host, input.decode()?).await?
        }
        "like" => {
            crate::comments::like(
                &app,
                peer,
                input.id("id")?,
                input.string("token")?,
                input.value["liked"].as_bool(),
            )
            .await?
        }
        "moderate-comment" => {
            crate::comments::moderate(&app, input.id("id")?, input.string("op")?).await?
        }
        "save-article" => content::save_article(&app, input.decode()?).await?,
        "delete-article" => content::delete_article(&app, input.id("id")?).await?,
        "restore-article-revision" => {
            content::restore_revision(&app, input.id("id")?, input.id("revision")?).await?
        }
        "save-post" => save_post(&app, &input).await?,
        "delete-post" => content::delete_post(&app, input.id("id")?).await?,
        "restore-content" => {
            content::restore_content(&app, input.string("kind")?, input.id("id")?).await?
        }
        "purge-content" => {
            content::purge_content(&app, input.string("kind")?, input.id("id")?).await?
        }
        "pin-post" => content::pin_post(&app, input.id("id")?, input.id("pinned")?).await?,
        "upload-image" => {
            let _guard = app.content_lock.write().await;
            let reference = media::store(&app, input.upload("image")?).await?;
            json!({"ok":true,"url":format!("/image?upload={}",&reference[3..])})
        }
        "render" => {
            if input.string("content")?.len()
                > Settings::load(&app).await?.number("article_max_bytes") as usize
            {
                return Err(Error::invalid("内容过长"));
            }
            json!({"html":crate::render::article(&input.value)})
        }
        "profile" => settings::profile(&app, &input).await?,
        "change-password" => settings::change_password(&app, &session, &input).await?,
        "save-settings" => settings::save(&app, &input).await?,
        _ => return Err(Error::not_found("接口不存在")),
    };
    if matches!(
        action,
        "plugin-admin" | "save-plugin" | "remove-plugin" | "purge-plugin-posts"
    ) {
        let id = parameters_id.as_deref().unwrap_or("");
        if !id.is_empty() {
            sqlx::query(
                "INSERT INTO events(resource,resource_id,operation) VALUES('plugins',?,'update')",
            )
            .bind(id)
            .execute(&app.db)
            .await?;
        }
    }
    Ok(Json(result).into_response())
}

/// 保存动态：先落盘图片，正文入库失败则清理已上传引用。
async fn save_post(app: &App, input: &Input) -> Result<Value> {
    let post: content::SavePost = input.decode()?;
    let mut uploaded = Vec::new();
    let result = async {
        for file in &input.files {
            if file.field == "images[]" || file.field == "images" {
                uploaded.push(media::store(app, &file.bytes).await?);
            }
        }
        content::save_post(app, post, uploaded.clone()).await
    }
    .await;
    if result.is_err() {
        for reference in &uploaded {
            media::delete_unused(app, reference).await?;
        }
    }
    result
}
