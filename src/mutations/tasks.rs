//! 后台任务提交类写操作：静态导出与评论计数同步。
use crate::{
    app::App,
    config::Settings,
    error::{Error, Result},
};
use serde_json::{Value, json};

/// 提交静态导出任务。
pub(super) async fn submit_export(app: &App) -> Result<Value> {
    let id = crate::tasks::submit(&app.tasks, &crate::tasks::Task::Export {})
        .await
        .map_err(crate::tasks::api_error)?;
    Ok(json!({"ok":true,"task_id":id}))
}

/// 提交评论计数同步任务；未配置 giscus 时拒绝。
pub(super) async fn submit_comment_sync(app: &App) -> Result<Value> {
    if !crate::comments::sync_available(&Settings::load(app).await?) {
        return Err(Error::invalid("请先配置支持同步的第三方评论服务"));
    }
    let id = crate::tasks::submit(&app.tasks, &crate::tasks::Task::CommentSync {})
        .await
        .map_err(crate::tasks::api_error)?;
    Ok(json!({"ok":true,"task_id":id}))
}
