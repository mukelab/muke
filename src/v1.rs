use crate::{
    api::{self, App},
    auth::{self, Session},
    error::{Error, Result},
};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Extension, MatchedPath, Path, Query, Request, State},
    http::{Method, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{MethodFilter, get, on, post},
};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::LazyLock};

static CONTRACT: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../contracts/openapi.json")).unwrap());
#[derive(Clone)]
pub struct Parameters(pub serde_json::Map<String, Value>);

pub fn router() -> Router<App> {
    let mut router = Router::new();
    for (path, methods) in CONTRACT["paths"].as_object().unwrap() {
        if matches!(
            path.as_str(),
            "/auth/login" | "/auth/refresh" | "/events/stream"
        ) {
            continue;
        }
        for method in methods.as_object().unwrap().keys() {
            let filter = match method.as_str() {
                "get" => MethodFilter::GET,
                "post" => MethodFilter::POST,
                "put" => MethodFilter::PUT,
                "patch" => MethodFilter::PATCH,
                "delete" => MethodFilter::DELETE,
                _ => unreachable!(),
            };
            router = router.route(&format!("/api/v1{path}"), on(filter, dispatch));
        }
    }
    router
        .route("/api/v1/auth/login", post(crate::devices::login))
        .route("/api/v1/auth/refresh", post(crate::devices::refresh))
        .route("/api/v1/events/stream", get(crate::events::stream))
        .route(
            "/api/v1/openapi.json",
            get(|| async { Json(CONTRACT.clone()) }),
        )
}

async fn dispatch(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(mut query): Query<HashMap<String, String>>,
    mut request: Request,
) -> Result<Response> {
    let path = request
        .extensions()
        .get::<MatchedPath>()
        .unwrap()
        .as_str()
        .strip_prefix("/api/v1")
        .unwrap()
        .to_owned();
    let method = request.method().as_str().to_lowercase();
    let operation = &CONTRACT["paths"][&path][&method];
    let mut parameters = serde_json::Map::new();
    if path.contains('{') {
        use axum::extract::FromRequestParts;
        let (mut parts, body) = request.into_parts();
        let Path(values) = Path::<HashMap<String, String>>::from_request_parts(&mut parts, &app)
            .await
            .map_err(|_| Error::invalid("路径参数无效"))?;
        for (key, value) in values {
            let field = operation["x-path-bindings"][&key]
                .as_str()
                .unwrap_or(&key)
                .to_owned();
            query.insert(field.clone(), value.clone());
            let numeric = operation["parameters"]
                .as_array()
                .is_some_and(|parameters| {
                    parameters.iter().any(|parameter| {
                        parameter["in"] == "path"
                            && parameter["name"] == key
                            && parameter["schema"]["type"] == "integer"
                    })
                });
            let value = if numeric {
                json!(
                    value
                        .parse::<i64>()
                        .map_err(|_| Error::invalid("ID 无效"))?
                )
            } else {
                json!(value)
            };
            parameters.insert(field, value);
        }
        request = Request::from_parts(parts, body);
    }
    let op = operation["operationId"].as_str().unwrap();
    match op {
        "pushStatus" => {
            return Ok(Json(
                crate::push::status(&app, &session, query.get("deviceId").unwrap()).await?,
            )
            .into_response());
        }
        "removePush" => {
            return Ok(Json(
                crate::push::unregister(&app, &session, query.get("deviceId").unwrap()).await?,
            )
            .into_response());
        }
        "testPush" => {
            return Ok(Json(
                crate::push::test(&app, &session, query.get("deviceId").unwrap()).await?,
            )
            .into_response());
        }
        "savePush" => {
            use axum::extract::FromRequest;
            let Json(input) = Json::<Value>::from_request(request, &app)
                .await
                .map_err(|_| Error::invalid("推送注册字段无效"))?;
            return Ok(Json(
                crate::push::register(&app, &session, query.get("deviceId").unwrap(), input)
                    .await?,
            )
            .into_response());
        }
        "listDevices" => {
            return Ok(Json(crate::devices::list(&app, &session).await?).into_response());
        }
        "revokeDevice" => {
            return Ok(Json(
                crate::devices::revoke(&app, &session, query.get("deviceId").unwrap()).await?,
            )
            .into_response());
        }
        "events" => {
            if let Some(before) = query.get("before") {
                let before = before
                    .parse::<i64>()
                    .map_err(|_| Error::invalid("事件游标无效"))?;
                return Ok(
                    Json(crate::events::history(&app, &session, before).await?).into_response()
                );
            }
            let after = query
                .get("after")
                .map(|s| s.parse::<i64>())
                .transpose()
                .map_err(|_| Error::invalid("事件游标无效"))?
                .unwrap_or(0);
            return Ok(Json(crate::events::list(&app, &session, after).await?).into_response());
        }
        "getPluginNative" => {
            session.require_admin()?;
            let plugin = app.plugins.get(query.get("id").unwrap())?;
            if let Some(native) = plugin.manifest().get("native") {
                crate::native::validate(native)
                    .map_err(|error| Error::invalid(error.to_string()))?;
            }
            return Ok(Json(json!({"id":plugin.id(),"native":plugin.manifest().get("native"),"fields":plugin.manifest()["fields"]})).into_response());
        }
        _ => {}
    }
    let action = operation["x-legacy-action"]
        .as_str()
        .ok_or_else(|| Error::Internal(format!("契约操作 {op} 缺少 x-legacy-action 映射")))?;
    query.insert("action".into(), action.into());
    if request.method() == Method::GET {
        api::api(State(app), Query(query), Extension(session)).await
    } else {
        request.extensions_mut().insert(Parameters(parameters));
        if matches!(request.method(), &Method::DELETE | &Method::PATCH)
            && !request.headers().contains_key(header::CONTENT_TYPE)
        {
            *request.body_mut() = Body::from("{}");
            request
                .headers_mut()
                .insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        }
        crate::mutations::post(State(app), Extension(session), Query(query), request).await
    }
}

pub async fn middleware(State(app): State<App>, mut request: Request, next: Next) -> Response {
    let request_id = auth::random_token().unwrap_or_default();
    let (method, path) = (request.method().clone(), request.uri().path().to_owned());
    let public_auth = matches!(
        request.uri().path(),
        "/api/v1/auth/login" | "/api/v1/auth/refresh"
    );
    let mut response = if public_auth {
        next.run(request).await
    } else if let Some(value) = request.headers().get(header::AUTHORIZATION) {
        let token = value
            .to_str()
            .ok()
            .and_then(|s| s.strip_prefix("Bearer "))
            .unwrap_or("");
        match crate::devices::session(&app, token).await {
            Ok(session) => {
                request.extensions_mut().insert(session);
                next.run(request).await
            }
            Err(error) => error.into_response(),
        }
    } else {
        auth::middleware(State(app), request, next).await
    };
    // 契约声明 201 的创建类操作：成功后从 200 提升为 Created
    if response.status() == axum::http::StatusCode::OK
        && method == Method::POST
        && CONTRACT["paths"][path.strip_prefix("/api/v1").unwrap_or("")]
            [&method.as_str().to_lowercase()]["responses"]
            .as_object()
            .is_some_and(|responses| responses.contains_key("201"))
    {
        *response.status_mut() = axum::http::StatusCode::CREATED;
    }
    if response.status().is_client_error() || response.status().is_server_error() {
        let status = response.status();
        let bytes = to_bytes(
            std::mem::replace(response.body_mut(), Body::empty()),
            1024 * 1024,
        )
        .await
        .unwrap_or_default();
        let raw: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let message = raw["error"].as_str().unwrap_or("请求失败");
        let code = match status.as_u16() {
            400 | 422 => "invalid_request",
            401 => "unauthorized",
            403 => "forbidden",
            404 => "not_found",
            409 => "conflict",
            429 => "rate_limited",
            _ => "request_failed",
        };
        response = (
            status,
            Json(json!({"error":{"code":code,"message":message,"request_id":request_id}})),
        )
            .into_response();
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    if let Ok(value) = request_id.parse() {
        response.headers_mut().insert("x-request-id", value);
    }
    response
}
