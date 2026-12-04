use crate::{
    api::App,
    auth::{self, Session},
    error::{Error, Result},
};
use axum::{
    Json,
    extract::{FromRequest, Request, State},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
    device_name: String,
}
#[derive(Deserialize)]
pub struct Refresh {
    refresh_token: String,
}

fn tokens(id: &str, access: &str, refresh: &str) -> Value {
    json!({"device_id":id,"access_token":access,"refresh_token":refresh,"token_type":"Bearer","expires_in":900,"refresh_expires_in":2592000})
}

pub async fn login(State(app): State<App>, request: Request) -> Result<Response> {
    let peer = auth::peer(&request)?;
    let Json(input) = Json::<Login>::from_request(request, &app)
        .await
        .map_err(|_| Error::invalid("登录字段无效"))?;
    let name = input.device_name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("设备名称需 1–80 字"));
    }
    let user = auth::verify_credentials(
        &app,
        peer,
        auth::Credentials {
            username: input.username,
            password: input.password,
        },
    )
    .await?;
    let (id, access, refresh) = (
        auth::random_token()?,
        auth::random_token()?,
        auth::random_token()?,
    );
    let now = chrono::Utc::now().timestamp();
    sqlx::query("INSERT INTO devices(id,user_id,name,access_hash,refresh_hash,access_expires,refresh_expires) VALUES(?,?,?,?,?,?,?)")
        .bind(&id).bind(user).bind(name).bind(auth::digest(&access)).bind(auth::digest(&refresh)).bind(now+900).bind(now+2592000).execute(&app.db).await?;
    Ok(Json(tokens(&id, &access, &refresh)).into_response())
}

pub async fn refresh(State(app): State<App>, Json(input): Json<Refresh>) -> Result<Response> {
    if input.refresh_token.len() != 64 {
        return Err(Error::unauthorized());
    }
    let (access, refresh) = (auth::random_token()?, auth::random_token()?);
    let now = chrono::Utc::now().timestamp();
    let id: Option<String> = sqlx::query_scalar("UPDATE devices SET access_hash=?,refresh_hash=?,access_expires=?,refresh_expires=? WHERE refresh_hash=? AND refresh_expires>? RETURNING id")
        .bind(auth::digest(&access)).bind(auth::digest(&refresh)).bind(now+900).bind(now+2592000).bind(auth::digest(&input.refresh_token)).bind(now).fetch_optional(&app.db).await?;
    Ok(Json(tokens(
        &id.ok_or_else(Error::unauthorized)?,
        &access,
        &refresh,
    ))
    .into_response())
}

pub async fn session(app: &App, token: &str) -> Result<Session> {
    if token.len() != 64 {
        return Err(Error::unauthorized());
    }
    let row: Option<(String,i64)> = sqlx::query_as("SELECT id,user_id FROM devices WHERE access_hash=? AND access_expires>? AND refresh_expires>?")
        .bind(auth::digest(token)).bind(chrono::Utc::now().timestamp()).bind(chrono::Utc::now().timestamp()).fetch_optional(&app.db).await?;
    let (id, user) = row.ok_or_else(Error::unauthorized)?;
    Ok(Session {
        id,
        csrf: String::new(),
        user: Some(user),
    })
}

pub async fn list(app: &App, session: &Session) -> Result<Value> {
    let rows = sqlx::query("SELECT id,name,created_at,access_expires,refresh_expires FROM devices WHERE user_id=? AND refresh_expires>? ORDER BY created_at DESC")
        .bind(session.require_admin()?).bind(chrono::Utc::now().timestamp()).fetch_all(&app.db).await?;
    Ok(
        json!({"devices":rows.into_iter().map(crate::api::row_json).collect::<Vec<_>>(),"current_device":session.id}),
    )
}
pub async fn revoke(app: &App, session: &Session, id: &str) -> Result<Value> {
    sqlx::query("DELETE FROM devices WHERE id=? AND user_id=?")
        .bind(id)
        .bind(session.require_admin()?)
        .execute(&app.db)
        .await?;
    Ok(json!({"ok":true}))
}
