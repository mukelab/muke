use crate::{
    api::App,
    auth::Session,
    error::{Error, Result},
};
use base64::Engine;
use serde_json::{Value, json};
use std::time::Duration;

fn encrypted(key: &str, auth: &str, body: &[u8]) -> anyhow::Result<Vec<u8>> {
    let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(key)?;
    let auth = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(auth)?;
    Ok(ece::encrypt(&key, &auth, body)?)
}
async fn require_device(app: &App, session: &Session, id: &str) -> Result<()> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND user_id=? AND refresh_expires>?)",
    )
    .bind(id)
    .bind(session.require_admin()?)
    .bind(chrono::Utc::now().timestamp())
    .fetch_one(&app.db)
    .await?;
    if !exists {
        return Err(Error::not_found("设备登录已失效"));
    }
    Ok(())
}
pub async fn status(app: &App, session: &Session, id: &str) -> Result<Value> {
    require_device(app, session, id).await?;
    let row=sqlx::query("SELECT enabled,attempts,last_error,delivered_cursor FROM push_subscriptions WHERE device_id=?").bind(id).fetch_optional(&app.db).await?;
    Ok(json!({"subscription":row.map(crate::api::row_json)}))
}
pub async fn register(app: &App, session: &Session, id: &str, input: Value) -> Result<Value> {
    require_device(app, session, id).await?;
    let endpoint = input["endpoint"].as_str().unwrap_or("");
    let key = input["p256dh"].as_str().unwrap_or("");
    let auth = input["auth"].as_str().unwrap_or("");
    let url = url::Url::parse(endpoint).map_err(|_| Error::invalid("推送地址无效"))?;
    if endpoint.len() > 4096
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || key.len() > 200
        || auth.len() > 100
    {
        return Err(Error::invalid("推送地址或加密密钥无效"));
    }
    encrypted(key, auth, b"check").map_err(|_| Error::invalid("推送加密密钥无效"))?;
    sqlx::query("INSERT INTO push_subscriptions(device_id,endpoint,p256dh,auth,delivered_cursor) VALUES(?,?,?,?,(SELECT COALESCE(MAX(id),0) FROM events)) ON CONFLICT(device_id) DO UPDATE SET endpoint=excluded.endpoint,p256dh=excluded.p256dh,auth=excluded.auth,enabled=1,attempts=0,next_attempt=0,last_error=''")
        .bind(id).bind(endpoint).bind(key).bind(auth).execute(&app.db).await?;
    status(app, session, id).await
}
pub async fn unregister(app: &App, session: &Session, id: &str) -> Result<Value> {
    require_device(app, session, id).await?;
    sqlx::query("DELETE FROM push_subscriptions WHERE device_id=?")
        .bind(id)
        .execute(&app.db)
        .await?;
    Ok(json!({"ok":true}))
}
pub async fn test(app: &App, session: &Session, id: &str) -> Result<Value> {
    require_device(app, session, id).await?;
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT endpoint,p256dh,auth FROM push_subscriptions WHERE device_id=? AND enabled=1",
    )
    .bind(id)
    .fetch_optional(&app.db)
    .await?;
    let (endpoint, key, auth) = row.ok_or_else(|| Error::invalid("请先启用推送"))?;
    let code = send(
        app,
        &endpoint,
        &key,
        &auth,
        &json!({"type":"test","device_id":id}),
    )
    .await
    .map_err(|_| Error::invalid("推送发送失败，请检查推送服务连接"))?;
    if !(200..300).contains(&code) {
        return Err(Error::invalid(format!("推送服务返回 HTTP {code}")));
    }
    Ok(json!({"ok":true}))
}
async fn send(
    app: &App,
    endpoint: &str,
    key: &str,
    auth: &str,
    message: &Value,
) -> anyhow::Result<u16> {
    let body = encrypted(key, auth, message.to_string().as_bytes())?;
    let headers = vec![
        ("Content-Encoding".into(), "aes128gcm".into()),
        ("Content-Type".into(), "application/octet-stream".into()),
        ("TTL".into(), "86400".into()),
        ("Urgency".into(), "normal".into()),
    ];
    let (status, _) = app
        .network
        .request(
            endpoint,
            "POST",
            &headers,
            Some(body),
            None,
            Duration::from_secs(15),
            false,
            4096,
            &app.shutdown,
        )
        .await?;
    Ok(status)
}

pub async fn run(app: App) -> anyhow::Result<()> {
    let mut prune_at = tokio::time::Instant::now();
    loop {
        if app.shutdown.is_cancelled() {
            break;
        }
        if let Err(error) = tick(&app).await {
            tracing::warn!(%error,"推送队列处理失败");
        }
        if tokio::time::Instant::now() >= prune_at {
            // Retain a month of replay history; offline devices resume from the oldest retained event.
            if let Err(error) = sqlx::query("DELETE FROM events WHERE created_at<strftime('%Y-%m-%dT%H:%M:%SZ','now','-30 days')").execute(&app.db).await {
                tracing::warn!(%error, "历史事件清理失败");
            }
            if let Err(error) = sqlx::query("DELETE FROM devices WHERE refresh_expires<=?")
                .bind(chrono::Utc::now().timestamp())
                .execute(&app.db)
                .await
            {
                tracing::warn!(%error, "过期设备清理失败");
            }
            prune_at = tokio::time::Instant::now() + Duration::from_secs(3600);
        }
        tokio::select! {_=app.shutdown.cancelled()=>break,_=tokio::time::sleep(Duration::from_secs(2))=>{}}
    }
    Ok(())
}
pub(crate) async fn tick(app: &App) -> anyhow::Result<()> {
    let outbox: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT id,resource_id,operation FROM event_outbox ORDER BY id LIMIT 100")
            .fetch_all(&app.tasks)
            .await?;
    for (id, resource, operation) in outbox {
        sqlx::query("INSERT OR IGNORE INTO events(resource,resource_id,operation,source_key) VALUES('tasks',?,?,?)").bind(resource).bind(operation).bind(format!("task-event:{id}")).execute(&app.db).await?;
        sqlx::query("DELETE FROM event_outbox WHERE id=?")
            .bind(id)
            .execute(&app.tasks)
            .await?;
    }
    let now = chrono::Utc::now().timestamp();
    let rows:Vec<(String,String,String,String,i64,i64)>=sqlx::query_as("SELECT s.device_id,s.endpoint,s.p256dh,s.auth,s.delivered_cursor,s.attempts FROM push_subscriptions s JOIN devices d ON d.id=s.device_id WHERE s.enabled=1 AND s.next_attempt<=? AND d.refresh_expires>? ORDER BY s.next_attempt LIMIT 20").bind(now).bind(now).fetch_all(&app.db).await?;
    for (device, endpoint, key, auth, after, attempts) in rows {
        let latest:Option<(i64,String,String,String)>=sqlx::query_as("SELECT id,resource,resource_id,operation FROM events WHERE id>? ORDER BY id DESC LIMIT 1").bind(after).fetch_optional(&app.db).await?;
        let Some((cursor, resource, resource_id, operation)) = latest else {
            continue;
        };
        let message = json!({"type":"change","device_id":device,"cursor":cursor,"resource":resource,"resource_id":resource_id,"operation":operation});
        let status = send(app, &endpoint, &key, &auth, &message).await;
        match status {
            Ok(code) if (200..300).contains(&code) => {
                sqlx::query("UPDATE push_subscriptions SET delivered_cursor=?,attempts=0,next_attempt=0,last_error='' WHERE device_id=? AND endpoint=?").bind(cursor).bind(&device).bind(&endpoint).execute(&app.db).await?;
            }
            Ok(404 | 410) => {
                sqlx::query("UPDATE push_subscriptions SET enabled=0,last_error='推送地址已失效，请在手机重新注册' WHERE device_id=? AND endpoint=?").bind(&device).bind(&endpoint).execute(&app.db).await?;
            }
            result => {
                let error = match result {
                    Ok(code) => format!("推送服务 HTTP {code}"),
                    Err(_) => "推送服务暂时无法连接".into(),
                };
                let delay = (30_i64 * 2_i64.pow(attempts.min(7) as u32)).min(3600);
                sqlx::query("UPDATE push_subscriptions SET attempts=attempts+1,next_attempt=?,last_error=? WHERE device_id=? AND endpoint=?").bind(now+delay).bind(error).bind(&device).bind(&endpoint).execute(&app.db).await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, database, network, plugins, tasks};
    use std::{
        path::Path,
        sync::{Arc, Mutex},
    };
    use tokio_util::sync::CancellationToken;
    async fn app(root: &Path, fixture: Arc<Mutex<network::TestResponses>>) -> App {
        let data = root.join("data");
        let mut client = network::Client::new(None);
        client.fixture = Some(fixture);
        let config = Config {
            data_dir: data.clone(),
            export_dir: root.join("dist"),
            frontend: Path::new(env!("CARGO_MANIFEST_DIR")).join("frontend"),
            ..Config::default()
        };
        let app = App {
            plugins: crate::plugins::Registry::default(),
            db: database::open(&data).await.unwrap(),
            tasks: tasks::open(&root.join("work")).await.unwrap(),
            network: client,
            data,
            config: Arc::new(config),
            shutdown: CancellationToken::new(),
            password_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            media_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            content_lock: Arc::new(tokio::sync::RwLock::new(())),
        };
        plugins::migrate(&app).await.unwrap();
        app
    }

    #[test]
    fn encrypted_payload_roundtrip() {
        let (key, auth) = ece::generate_keypair_and_auth_secret().unwrap();
        let encoder = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let body = br#"{"type":"change","cursor":15}"#;
        let ciphertext = encrypted(
            &encoder.encode(key.pub_as_raw().unwrap()),
            &encoder.encode(auth),
            body,
        )
        .unwrap();
        assert_eq!(
            ece::decrypt(&key.raw_components().unwrap(), &auth, &ciphertext).unwrap(),
            body
        );
        assert!(encrypted("invalid", "invalid", body).is_err());
    }
    #[tokio::test]
    async fn delivery_retries_expires_and_revokes() {
        let root = tempfile::tempdir().unwrap();
        let fixture = Arc::new(Mutex::new(network::TestResponses::default()));
        let app = app(root.path(), fixture.clone()).await;
        sqlx::query("INSERT INTO users(id,name,password) VALUES(1,'tester','unused')")
            .execute(&app.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO devices(id,user_id,name,access_hash,refresh_hash,access_expires,refresh_expires) VALUES('device',1,'test','access','refresh',9999999999,9999999999)").execute(&app.db).await.unwrap();
        let session = Session {
            user: Some(1),
            ..Session::default()
        };
        let (key, auth) = ece::generate_keypair_and_auth_secret().unwrap();
        let encoder = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let endpoint = "https://push.example.test/topic";
        let input = json!({"endpoint":endpoint,"p256dh":encoder.encode(key.pub_as_raw().unwrap()),"auth":encoder.encode(auth)});
        assert!(
            register(&app, &Session::default(), "device", input.clone())
                .await
                .is_err()
        );
        assert!(
            register(&app, &session, "missing", input.clone())
                .await
                .is_err()
        );
        let mut invalid = input.clone();
        invalid["endpoint"] = json!("http://example.test");
        assert!(register(&app, &session, "device", invalid).await.is_err());
        register(&app, &session, "device", input.clone())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO events(resource,resource_id,operation) VALUES('posts','1','insert')",
        )
        .execute(&app.db)
        .await
        .unwrap();
        tick(&app).await.unwrap();
        let state = status(&app, &session, "device").await.unwrap();
        assert_eq!(state["subscription"]["attempts"], 1);
        assert_eq!(state["subscription"]["delivered_cursor"], 0);
        fixture
            .lock()
            .unwrap()
            .responses
            .insert(endpoint.into(), vec![]);
        sqlx::query("UPDATE push_subscriptions SET next_attempt=0")
            .execute(&app.db)
            .await
            .unwrap();
        tick(&app).await.unwrap();
        assert_eq!(
            status(&app, &session, "device").await.unwrap()["subscription"]["delivered_cursor"],
            1
        );
        tick(&app).await.unwrap();
        assert_eq!(fixture.lock().unwrap().requests.len(), 2);
        sqlx::query(
            "INSERT INTO events(resource,resource_id,operation) VALUES('posts','2','insert')",
        )
        .execute(&app.db)
        .await
        .unwrap();
        fixture
            .lock()
            .unwrap()
            .statuses
            .insert(endpoint.into(), 410);
        tick(&app).await.unwrap();
        assert_eq!(
            status(&app, &session, "device").await.unwrap()["subscription"]["enabled"],
            0
        );
        register(&app, &session, "device", input).await.unwrap();
        assert_eq!(
            status(&app, &session, "device").await.unwrap()["subscription"]["delivered_cursor"],
            1
        );
        sqlx::query("DELETE FROM devices")
            .execute(&app.db)
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM push_subscriptions")
            .fetch_one(&app.db)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }
}
