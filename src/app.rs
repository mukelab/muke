use serde_json::{Value, json};
use sqlx::{Column, Row, SqlitePool, TypeInfo, ValueRef, sqlite::SqliteRow};
use std::{path::PathBuf, sync::Arc};

/// 全局应用状态：数据库/任务连接池、插件注册表、网络客户端、并发闸门与关停信号。
#[derive(Clone)]
pub struct App {
    pub plugins: crate::plugins::Registry,
    pub db: SqlitePool,
    pub tasks: SqlitePool,
    pub network: crate::network::Client,
    pub shutdown: tokio_util::sync::CancellationToken,
    pub data: PathBuf,
    pub config: Arc<crate::config::Config>,
    pub password_slots: Arc<tokio::sync::Semaphore>,
    pub media_slots: Arc<tokio::sync::Semaphore>,
    pub content_lock: Arc<tokio::sync::RwLock<()>>,
}

/// sqlite 行转 JSON 对象：INTEGER/REAL 按数值还原，其余类型按文本。
pub fn row_json(row: SqliteRow) -> Value {
    let mut object = serde_json::Map::new();
    for col in row.columns() {
        let value = match row.try_get_raw(col.ordinal()).unwrap().type_info().name() {
            "INTEGER" => json!(row.get::<Option<i64>, _>(col.ordinal())),
            "REAL" => json!(row.get::<Option<f64>, _>(col.ordinal())),
            _ => json!(row.get::<Option<String>, _>(col.ordinal())),
        };
        object.insert(col.name().into(), value);
    }
    Value::Object(object)
}
