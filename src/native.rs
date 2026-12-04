use crate::native_contract::{NativeAction, NativePage, NativeUi};
use anyhow::{Context, Result, bail};
use serde_json::Value;

pub fn validate(value: &Value) -> Result<()> {
    let native: NativeUi = serde_json::from_value(value.clone()).context("原生页面描述格式无效")?;
    if native.version != 1 || native.pages.len() > 20 {
        bail!("原生页面版本必须为 1，最多 20 页");
    }
    for page in &native.pages {
        validate_page(page, 0)?;
    }
    Ok(())
}
fn validate_page(page: &NativePage, depth: usize) -> Result<()> {
    if depth > 3 || page.id.is_empty() || page.title.is_empty() || page.collection.is_empty() {
        bail!("原生页面需声明 id、title 和 collection，嵌套最多 3 层");
    }
    if page.paginated == Some(true) && (depth != 0 || page.collection.contains(['.', '*'])) {
        bail!("分页页面的 collection 必须为顶层列表字段");
    }
    if let Some(image) = &page.image_template
        && (!image.starts_with('/') || image.starts_with("//"))
    {
        bail!("原生图片模板必须为站内绝对路径");
    }
    for action in page.actions.iter().flatten() {
        validate_action(action)?;
    }
    for child in page.children.iter().flatten() {
        validate_page(child, depth + 1)?;
    }
    Ok(())
}
fn validate_action(action: &NativeAction) -> Result<()> {
    if action.title.is_empty()
        || action
            .target
            .as_deref()
            .is_some_and(|target| !matches!(target, "admin" | "sync"))
    {
        bail!("原生动作标题或目标无效");
    }
    for value in [
        &action.values,
        &action.bindings,
        &action.initial_bindings,
        &action.data_bindings,
    ]
    .into_iter()
    .flatten()
    {
        if !value.is_object() {
            bail!("原生动作参数必须为对象");
        }
    }
    for mapping in [
        &action.bindings,
        &action.initial_bindings,
        &action.data_bindings,
    ]
    .into_iter()
    .flatten()
    {
        if !mapping.as_object().unwrap().values().all(Value::is_string) {
            bail!("原生字段绑定必须为字符串路径");
        }
    }
    for field in action.fields.iter().flatten() {
        if field.key.is_empty()
            || field.title.is_empty()
            || !matches!(
                field.r#type.as_str(),
                "text" | "multiline" | "password" | "number" | "boolean" | "select"
            )
            || field
                .choices_source
                .as_deref()
                .is_some_and(|source| source != "models")
            || field
                .value_type
                .as_deref()
                .is_some_and(|kind| !matches!(kind, "integer" | "string"))
        {
            bail!("原生表单字段无效");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn rejects_malformed_native_protocol() {
        let mut value = json!({"version":1,"pages":[{"id":"items","title":"列表","collection":"items","actions":[{"title":"编辑","fields":[{"key":"name","title":"名称","type":"text"}]}]}]});
        validate(&value).unwrap();
        value["pages"][0]["actions"][0]["bindings"] = json!({"id":42});
        assert!(validate(&value).is_err());
        value["pages"][0]["actions"][0]["bindings"] = json!({"id":"id"});
        value["pages"][0]["image_template"] = json!("https://other.example/image");
        assert!(validate(&value).is_err());
    }
    #[test]
    fn bundled_wallpaper_descriptor_validates() {
        let manifest: Value =
            serde_json::from_str(include_str!("../plugins/wallpapers/backend/manifest.json"))
                .unwrap();
        validate(&manifest["native"]).unwrap();
        let rss: Value =
            serde_json::from_str(include_str!("../plugins/rss/backend/manifest.json")).unwrap();
        validate(&rss["native"]).unwrap();
    }
}
