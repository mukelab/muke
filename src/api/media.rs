//! 文件类端点：上传图片引用解析、图片服务（含头像/封面/gravatar/插件图）、静态站 ZIP 下载。
use super::{App, text};
use crate::{
    auth::Session,
    error::{Error, Result},
};
use axum::{
    extract::{Query, State},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::collections::HashMap;

/// 校验上传文件名：32 位十六进制词干 + 受支持的图片扩展名。
pub fn upload_name(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    stem.len() == 32
        && stem
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        && matches!(ext, "jpg" | "png" | "webp" | "gif" | "avif")
}

/// `up:` 引用的图片元信息（地址、缩略图地址、尺寸、体积）；路径必须仍在 uploads 内。
pub(crate) async fn upload_info(app: &App, reference: &str) -> Option<Value> {
    let name = reference.strip_prefix("up:")?;
    if !upload_name(name) {
        return None;
    }
    let root = tokio::fs::canonicalize(app.data.join("uploads"))
        .await
        .ok()?;
    let path = tokio::fs::canonicalize(root.join(name)).await.ok()?;
    if !path.starts_with(&root) {
        return None;
    }
    let bytes = tokio::fs::metadata(&path).await.ok()?.len();
    let (width, height) = if name.ends_with(".avif") {
        let (width, height, _) = crate::media::inspect(app, &path, &app.shutdown)
            .await
            .ok()?;
        (width, height)
    } else {
        tokio::task::spawn_blocking(move || image::image_dimensions(path))
            .await
            .ok()?
            .ok()?
    };
    Some(
        json!({"ref":reference,"url":format!("/image?upload={name}"),"thumb":format!("/image?upload={name}&thumb=1"),"width":width,"height":height,"bytes":bytes}),
    )
}

/// 图片服务路由：头像/封面 → 资料；gravatar → 代理缓存；插件引用 → 插件文件；
/// 其余按上传名服务原图或 WebP 缩略图。
pub async fn image_file(
    State(app): State<App>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response> {
    for (key, kind) in [
        ("avatar", crate::media::ProfileImage::Avatar),
        ("cover", crate::media::ProfileImage::Cover),
    ] {
        if params.contains_key(key) {
            return crate::media::profile_response(&app, kind).await;
        }
    }
    if !params.contains_key("upload")
        && let Some(hash) = params.get("gravatar")
    {
        return crate::media::gravatar(&app, hash).await;
    }
    if !params.contains_key("upload")
        && let Some(response) = crate::plugins::image(&app, &params).await?
    {
        return Ok(response);
    }
    let name = text(&params, "upload");
    if !upload_name(name) {
        return Err(Error::not_found("图片不存在"));
    }
    let missing = || Error::not_found("图片不存在");
    let root = tokio::fs::canonicalize(app.data.join("uploads"))
        .await
        .map_err(|_| missing())?;
    let path = tokio::fs::canonicalize(root.join(name))
        .await
        .map_err(|_| missing())?;
    if !path.starts_with(root) {
        return Err(missing());
    }
    let thumbnail = if text(&params, "thumb") == "1" {
        match crate::plugins::thumbnail(&app, &format!("up:{name}")).await {
            Some(path) => Some(path),
            None => match crate::media::cached_thumbnail(&app, name, &path).await {
                Ok(path) => Some(path),
                Err(error) => {
                    tracing::warn!(error=%error,"缩略图生成失败，返回原图");
                    None
                }
            },
        }
    } else {
        None
    };
    let mime = if thumbnail.is_some() {
        "image/webp"
    } else {
        match name.rsplit('.').next().unwrap() {
            "jpg" => "image/jpeg",
            "png" => "image/png",
            "gif" => "image/gif",
            "avif" => "image/avif",
            _ => "image/webp",
        }
    };
    let path = thumbnail.unwrap_or(path);
    let mut service = tower_http::services::ServeFile::new_with_mime(path, &mime.parse().unwrap());
    let response = service
        .try_call(axum::http::Request::new(axum::body::Body::empty()))
        .await
        .map_err(|_| missing())?;
    Ok(response.into_response())
}

/// 打包最近一次静态导出为 ZIP 下载；缓存比产物新时直接复用。
pub(crate) async fn static_site_zip(app: &App, session: &Session) -> Result<Response> {
    session.require_admin()?;
    if !app.config.export_dir.join("index.html").is_file() {
        return Err(Error::invalid("还没有生成静态站点，请先点「生成静态站点」"));
    }
    let zip = app.data.join("static-site.zip");
    let export_dir = app.config.export_dir.clone();
    let stale = {
        let zip = zip.clone();
        tokio::task::spawn_blocking(move || {
            let newest = crate::archive::newest_modified(&export_dir)?;
            Ok::<_, std::io::Error>(
                std::fs::metadata(&zip)
                    .and_then(|metadata| metadata.modified())
                    .map(|time| time < newest)
                    .unwrap_or(true),
            )
        })
        .await
        .map_err(|error| crate::tasks::api_error(error.into()))?
        .map_err(|error| crate::tasks::api_error(error.into()))?
    };
    if stale {
        let export_dir = app.config.export_dir.clone();
        let zip = zip.clone();
        tokio::task::spawn_blocking(move || crate::archive::zip_tree(&export_dir, &zip))
            .await
            .map_err(|error| crate::tasks::api_error(error.into()))?
            .map_err(crate::tasks::api_error)?;
    }
    let bytes = tokio::fs::read(&zip)
        .await
        .map_err(|error| crate::tasks::api_error(error.into()))?;
    let mut response = bytes.into_response();
    response.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/zip"),
    );
    response.headers_mut().insert(
        axum::http::header::CONTENT_DISPOSITION,
        axum::http::HeaderValue::from_static("attachment; filename=\"muke-static-site.zip\""),
    );
    Ok(response)
}
