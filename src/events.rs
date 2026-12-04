use crate::{
    api::App,
    auth::Session,
    error::{Error, Result},
};
use axum::{
    extract::{Extension, Query, State},
    response::{
        Sse,
        sse::{Event, KeepAlive},
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{convert::Infallible, time::Duration};

#[derive(Deserialize, Default)]
pub struct Cursor {
    #[serde(default)]
    pub after: i64,
}

pub async fn list(app: &App, session: &Session, after: i64) -> Result<Value> {
    session.require_admin()?;
    if after < 0 {
        return Err(Error::invalid("事件游标无效"));
    }
    let oldest: i64 = sqlx::query_scalar("SELECT COALESCE(MIN(id),0) FROM events")
        .fetch_one(&app.db)
        .await?;
    let reset = after > 0 && oldest > after + 1;
    let rows=sqlx::query("SELECT id,resource,resource_id,operation,created_at FROM events WHERE id>? ORDER BY id LIMIT 100")
        .bind(after).fetch_all(&app.db).await?;
    let events: Vec<Value> = rows.into_iter().map(crate::api::row_json).collect();
    let next = events
        .last()
        .and_then(|value| value["id"].as_i64())
        .unwrap_or(after);
    Ok(json!({"events":events,"next_cursor":next,"reset":reset}))
}
pub async fn history(app: &App, session: &Session, before: i64) -> Result<Value> {
    session.require_admin()?;
    if before < 0 {
        return Err(Error::invalid("事件游标无效"));
    }
    let rows = sqlx::query("SELECT id,resource,resource_id,operation,created_at FROM events WHERE (?=0 OR id<?) ORDER BY id DESC LIMIT 100")
        .bind(before).bind(before).fetch_all(&app.db).await?;
    let events: Vec<Value> = rows.into_iter().map(crate::api::row_json).collect();
    let next = events
        .last()
        .and_then(|value| value["id"].as_i64())
        .unwrap_or(0);
    Ok(json!({"events":events,"next_cursor":next,"reset":false}))
}
pub async fn stream(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(cursor): Query<Cursor>,
) -> Result<impl axum::response::IntoResponse> {
    session.require_admin()?;
    if cursor.after < 0 {
        return Err(Error::invalid("事件游标无效"));
    }
    let output = async_stream::stream! {
        let mut after=cursor.after;
        loop {
            let now=chrono::Utc::now().timestamp();
            let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND access_expires>? UNION ALL SELECT 1 FROM sessions WHERE id=? AND expires_at>?)")
                .bind(&session.id).bind(now).bind(&session.id).bind(now).fetch_one(&app.db).await.unwrap_or(false);
            if !valid { break; }
            match list(&app,&session,after).await {
                Ok(data)=>{ for event in data["events"].as_array().unwrap() {
                    after=event["id"].as_i64().unwrap();
                    yield Ok::<_,Infallible>(Event::default().id(after.to_string()).event("change").data(event.to_string()));
                } },
                Err(_)=>break,
            }
            tokio::select! { _=app.shutdown.cancelled()=>break, _=tokio::time::sleep(Duration::from_secs(2))=>{} }
        }
    };
    Ok(Sse::new(output).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}
