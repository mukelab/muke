//! 插件写操作：安装/仓库扫描、触发同步与管理端操作（含多部分上传）。
use super::Input;
use crate::{
    app::App,
    error::{Error, Result},
};
use serde_json::{Value, json};

/// 安装插件或扫描仓库：按 source_kind 解析来源后提交对应后台任务。
pub(super) async fn install(app: &App, discover: bool, input: &Input) -> Result<Value> {
    let kind = input.string("source_kind")?;
    let source = crate::plugins::install::source(kind, input.string("source")?)
        .map_err(|error| Error::invalid(error.to_string()))?;
    let task = if discover {
        crate::tasks::Task::PluginDiscover {
            source_kind: kind.into(),
            source,
        }
    } else {
        let path =
            crate::plugins::install::subdirectory(input.value["path"].as_str().unwrap_or(""))
                .map_err(|error| Error::invalid(error.to_string()))?;
        crate::tasks::Task::PluginInstall {
            source_kind: kind.into(),
            source,
            path,
        }
    };
    let id = crate::tasks::submit(&app.tasks, &task)
        .await
        .map_err(crate::tasks::api_error)?;
    Ok(json!({"ok":true,"task_id":id}))
}

/// 触发插件同步；all=1 表示全量（含历史回填）。
pub(super) async fn sync(app: &App, input: &Input) -> Result<Value> {
    let mut params = input.value.get("params").cloned().unwrap_or(json!({}));
    if !params.is_object() {
        return Err(Error::invalid("插件任务参数必须为对象"));
    }
    params["all"] = json!(input.value["all"] == 1 || input.value["all"] == true);
    crate::plugins::enqueue(app, input.string("id")?, params).await
}

/// 插件管理端操作：无文件走 admin，带文件走 upload。
pub(super) async fn admin(app: &App, input: &Input) -> Result<Value> {
    let plugin = crate::plugins::enabled(app, input.string("id")?).await?;
    if input.files.is_empty() {
        plugin.admin(app, input.value.clone()).await
    } else {
        plugin
            .upload(app, input.value.clone(), input.files.clone())
            .await
    }
}
