use crate::{
    api::App,
    error::{Error, Result},
    tasks,
};
use anyhow::{Context, bail};
use serde_json::{Value, json};
use sqlx::FromRow;
use std::{sync::LazyLock, time::Duration};
use tokio::sync::Semaphore;

static SLOTS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(2));

#[derive(FromRow)]
struct Profile {
    id: i64,
    name: String,
    protocol: String,
    base_url: String,
    api_key: String,
    model: String,
    max_tokens: i64,
}

pub async fn list(app: &App) -> Result<Value> {
    let profiles = sqlx::query_as::<_, Profile>("SELECT * FROM llm_profiles ORDER BY id")
        .fetch_all(&app.db)
        .await?;
    let calls = sqlx::query("SELECT id,profile_id,plugin,task_id,model,status,input_tokens,output_tokens,created_at FROM llm_calls ORDER BY id DESC LIMIT 50")
        .fetch_all(&app.db).await?.into_iter().map(crate::api::row_json).collect::<Vec<_>>();
    let usage: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT plugin, COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0) FROM llm_calls WHERE status='succeeded' AND plugin<>'' GROUP BY plugin ORDER BY 3+4 DESC",
    )
    .fetch_all(&app.db)
    .await?;
    Ok(json!({
        "profiles":profiles.into_iter().map(|p| json!({"id":p.id,"name":p.name,"protocol":p.protocol,"base_url":p.base_url,"model":p.model,"max_tokens":p.max_tokens,"has_key":!p.api_key.is_empty()})).collect::<Vec<_>>(),
        "calls":calls,
        "by_plugin":usage.into_iter().map(|(plugin,calls,input,output)| json!({
            "plugin":plugin,"calls":calls,"input_tokens":input,"output_tokens":output,"total_tokens":input+output
        })).collect::<Vec<_>>(),
    }))
}

/// 每日配额检查：settings 里 plugin:<id>:llm_daily_tokens > 0 时，
/// 当日已成功消耗（输入+输出）达到上限即拒绝调用。
async fn enforce_quota(app: &App, plugin: &str) -> anyhow::Result<()> {
    let quota: i64 = sqlx::query_scalar("SELECT value FROM settings WHERE key=?")
        .bind(format!("plugin:{plugin}:llm_daily_tokens"))
        .fetch_optional(&app.db)
        .await?
        .and_then(|value: String| value.parse().ok())
        .unwrap_or(0);
    if quota <= 0 {
        return Ok(());
    }
    let used: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(input_tokens+output_tokens),0) FROM llm_calls WHERE plugin=? AND status='succeeded' AND date(created_at)=date('now')",
    )
    .bind(plugin)
    .fetch_one(&app.db)
    .await?;
    if used >= quota {
        bail!("已达到该插件今日模型配额（{used}/{quota} tokens），明天恢复或上调限额");
    }
    Ok(())
}

pub async fn save(app: &App, input: &Value) -> Result<Value> {
    let text = |key: &str, limit| -> Result<String> {
        let value = input[key].as_str().unwrap_or("").trim();
        if value.is_empty() || value.len() > limit || value.contains(['\r', '\n']) {
            return Err(Error::invalid(format!("{key} 无效")));
        }
        Ok(value.into())
    };
    let name = text("name", 120)?;
    let protocol = text("protocol", 30)?;
    if !matches!(
        protocol.as_str(),
        "responses" | "chat_completions" | "anthropic"
    ) {
        return Err(Error::invalid("模型协议无效"));
    }
    let base_url = text("base_url", 1000)?.trim_end_matches('/').to_owned();
    let url = crate::network::parse_url(&base_url).map_err(|e| Error::invalid(e.to_string()))?;
    if url.query().is_some() || url.fragment().is_some() {
        return Err(Error::invalid("模型地址不能包含查询参数或片段"));
    }
    let model = text("model", 200)?;
    let max_tokens = input["max_tokens"].as_i64().unwrap_or(2048);
    if !(256..=16384).contains(&max_tokens) {
        return Err(Error::invalid("输出上限应为 256–16384 tokens"));
    }
    let id = input["id"].as_i64();
    let _guard = app.content_lock.write().await;
    let previous = if let Some(id) = id {
        Some(
            sqlx::query_as::<_, Profile>("SELECT * FROM llm_profiles WHERE id=?")
                .bind(id)
                .fetch_optional(&app.db)
                .await?
                .ok_or_else(|| Error::not_found("模型配置不存在"))?,
        )
    } else {
        None
    };
    let key = input["api_key"].as_str().unwrap_or("").trim();
    if key.len() > 4000 || key.contains(['\r', '\n']) {
        return Err(Error::invalid("API Key 无效"));
    }
    let key = if key.is_empty() {
        if let Some(old) = &previous {
            if old.base_url != base_url {
                return Err(Error::invalid("修改接口地址时请重新填写 API Key"));
            }
            old.api_key.clone()
        } else {
            return Err(Error::invalid("请填写 API Key"));
        }
    } else {
        key.to_owned()
    };
    let id: i64 = sqlx::query_scalar("INSERT INTO llm_profiles(id,name,protocol,base_url,api_key,model,max_tokens) VALUES(?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name,protocol=excluded.protocol,base_url=excluded.base_url,api_key=excluded.api_key,model=excluded.model,max_tokens=excluded.max_tokens RETURNING id")
        .bind(id).bind(name).bind(protocol).bind(base_url).bind(key).bind(model).bind(max_tokens).fetch_one(&app.db).await?;
    Ok(json!({"ok":true,"id":id}))
}

pub async fn remove(app: &App, id: i64) -> Result<Value> {
    let _guard = app.content_lock.write().await;
    sqlx::query("DELETE FROM llm_profiles WHERE id=?")
        .bind(id)
        .execute(&app.db)
        .await?;
    Ok(json!({"ok":true}))
}

/// 一键连通性测试：可用表单当前值（未保存也可测，密钥留空回退已保存值），
/// 或只传 id 测试已保存配置。发起一次最小请求，不写入调用记录。
pub async fn test(app: &App, input: &Value) -> Result<Value> {
    let started = std::time::Instant::now();
    let profile = if input.get("protocol").is_some() {
        let field = |key: &str| -> Result<String> {
            let value = input[key].as_str().unwrap_or("").trim();
            if value.is_empty() || value.len() > 1000 || value.contains(['\r', '\n']) {
                return Err(Error::invalid(format!("{key} 无效")));
            }
            Ok(value.into())
        };
        let protocol = field("protocol")?;
        if !matches!(
            protocol.as_str(),
            "responses" | "chat_completions" | "anthropic"
        ) {
            return Err(Error::invalid("模型协议无效"));
        }
        let base_url = field("base_url")?.trim_end_matches('/').to_owned();
        let url =
            crate::network::parse_url(&base_url).map_err(|e| Error::invalid(e.to_string()))?;
        if url.query().is_some() || url.fragment().is_some() {
            return Err(Error::invalid("模型地址不能包含查询参数或片段"));
        }
        let model = field("model")?;
        if model.len() > 200 {
            return Err(Error::invalid("model 无效"));
        }
        let max_tokens = input["max_tokens"].as_i64().unwrap_or(2048);
        if !(256..=16384).contains(&max_tokens) {
            return Err(Error::invalid("输出上限应为 256–16384 tokens"));
        }
        let key = input["api_key"].as_str().unwrap_or("").trim();
        if key.len() > 4000 || key.contains(['\r', '\n']) {
            return Err(Error::invalid("API Key 无效"));
        }
        let id = input["id"].as_i64();
        let key = if key.is_empty() {
            match id {
                Some(id) => {
                    let previous =
                        sqlx::query_as::<_, Profile>("SELECT * FROM llm_profiles WHERE id=?")
                            .bind(id)
                            .fetch_optional(&app.db)
                            .await?
                            .ok_or_else(|| Error::not_found("模型配置不存在"))?;
                    if previous.base_url != base_url {
                        return Err(Error::invalid("修改接口地址时请重新填写 API Key"));
                    }
                    previous.api_key
                }
                None => return Err(Error::invalid("请填写 API Key")),
            }
        } else {
            key.to_owned()
        };
        Profile {
            id: id.unwrap_or_default(),
            name: String::new(),
            protocol,
            base_url,
            api_key: key,
            model,
            max_tokens,
        }
    } else {
        let id = input["id"]
            .as_i64()
            .ok_or_else(|| Error::invalid("缺少模型配置"))?;
        sqlx::query_as::<_, Profile>("SELECT * FROM llm_profiles WHERE id=?")
            .bind(id)
            .fetch_optional(&app.db)
            .await?
            .ok_or_else(|| Error::not_found("模型配置不存在"))?
    };
    let (address, headers, body) =
        payload(&profile, "这是一次连通性测试，请只回复两个字：正常", "ping");
    let (status, bytes) = app
        .network
        .request(
            &address,
            "POST",
            &headers,
            Some(serde_json::to_vec(&body).map_err(|e| Error::invalid(e.to_string()))?),
            None,
            Duration::from_secs(30),
            true,
            2 * 1024 * 1024,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
        .map_err(|error| Error::invalid(format!("无法连接模型服务：{error}")))?;
    if !(200..300).contains(&status) {
        return Err(Error::invalid(format!(
            "模型服务返回 HTTP {status}，请检查地址、密钥或额度"
        )));
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| Error::invalid("模型服务没有返回 JSON"))?;
    // 连通性以协议形状为准（截断也算连通），尽力提取回复文本
    let shape = match profile.protocol.as_str() {
        "responses" => value["output"].is_array() || value["status"].is_string(),
        "chat_completions" => value["choices"].is_array(),
        "anthropic" => value["content"].is_array() || value["stop_reason"].is_string(),
        _ => false,
    };
    if !shape {
        return Err(Error::invalid(
            "模型服务已连接，但返回格式不符合所选协议，请核对协议类型",
        ));
    }
    let text = response(&profile.protocol, &value)
        .ok()
        .and_then(|value| value["text"].as_str().map(str::to_owned))
        .unwrap_or_default();
    Ok(json!({"ok":true,"ms":started.elapsed().as_millis(),"text":text}))
}

fn payload(
    profile: &Profile,
    instructions: &str,
    input: &str,
) -> (String, Vec<(String, String)>, Value) {
    payload_round(profile, instructions, input, None, &[], false)
}

/// 单轮请求载荷：input 为首轮材料，transcript 为工具轮次追加的协议原生消息。
/// tools 为插件声明的归一化工具（name/description/parameters），各协议自行转译。
#[allow(clippy::type_complexity)]
fn payload_round(
    profile: &Profile,
    instructions: &str,
    input: &str,
    tools: Option<&[Value]>,
    transcript: &[Value],
    stream: bool,
) -> (String, Vec<(String, String)>, Value) {
    let mut headers = vec![("Content-Type".into(), "application/json".into())];
    let (path, mut body) = match profile.protocol.as_str() {
        "responses" => {
            let mut items = vec![json!({"role":"user","content":input})];
            items.extend(transcript.iter().cloned());
            (
                "responses",
                json!({"model":profile.model,"instructions":instructions,"input":items,"max_output_tokens":profile.max_tokens,"store":false}),
            )
        }
        "chat_completions" => {
            let mut messages = vec![
                json!({"role":"system","content":instructions}),
                json!({"role":"user","content":input}),
            ];
            messages.extend(transcript.iter().cloned());
            (
                "chat/completions",
                json!({"model":profile.model,"messages":messages,"max_completion_tokens":profile.max_tokens}),
            )
        }
        "anthropic" => {
            headers.push(("x-api-key".into(), profile.api_key.clone()));
            headers.push(("anthropic-version".into(), "2023-06-01".into()));
            let mut messages = vec![json!({"role":"user","content":input})];
            messages.extend(transcript.iter().cloned());
            (
                "messages",
                json!({"model":profile.model,"system":instructions,"messages":messages,"max_tokens":profile.max_tokens}),
            )
        }
        _ => unreachable!(),
    };
    if let Some(tools) = tools
        && !tools.is_empty()
    {
        body["tools"] = match profile.protocol.as_str() {
            "chat_completions" => json!(tools.iter().map(|tool| json!({
                "type":"function",
                "function":{"name":tool["name"],"description":tool["description"],"parameters":tool["parameters"]}
            })).collect::<Vec<_>>()),
            "anthropic" => json!(tools.iter().map(|tool| json!({
                "name":tool["name"],"description":tool["description"],"input_schema":tool["parameters"]
            })).collect::<Vec<_>>()),
            "responses" => json!(tools.iter().map(|tool| json!({
                "type":"function","name":tool["name"],"description":tool["description"],"parameters":tool["parameters"]
            })).collect::<Vec<_>>()),
            _ => unreachable!(),
        };
    }
    if stream {
        body["stream"] = json!(true);
        if profile.protocol == "chat_completions" {
            // 末尾 chunk 附带用量；不支持的兼容端点按 0 记账
            body["stream_options"] = json!({"include_usage": true});
        }
    }
    if profile.protocol != "anthropic" {
        headers.push((
            "Authorization".into(),
            format!("Bearer {}", profile.api_key),
        ));
    }
    (format!("{}/{path}", profile.base_url), headers, body)
}

/// 一轮模型响应的归一化结果：要么是终态文本，要么是待执行的工具调用。
enum Round {
    Done { text: String, usage: (i64, i64) },
    Tools { calls: Vec<(String, String, Value)> },
}

/// 解析一轮响应：返回 (id, name, arguments-JSON) 列表或终态文本。
fn round(protocol: &str, value: &Value) -> anyhow::Result<Round> {
    let calls = match protocol {
        "chat_completions" => value["choices"][0]["message"]["tool_calls"]
            .as_array()
            .map(|calls| {
                calls.iter().map(|call| json!({
                    "id":call["id"],"name":call["function"]["name"],
                    "arguments":call["function"]["arguments"].as_str().and_then(|raw| serde_json::from_str::<Value>(raw).ok()).unwrap_or(json!({})),
                })).collect::<Vec<_>>()
            }),
        "anthropic" => value["content"].as_array().map(|parts| {
            parts.iter().filter(|part| part["type"]=="tool_use").map(|part| json!({
                "id":part["id"],"name":part["name"],"arguments":part["input"],
            })).collect::<Vec<_>>()
        }),
        "responses" => value["output"].as_array().map(|items| {
            items.iter().filter(|item| item["type"]=="function_call").map(|item| json!({
                "id":item["call_id"],"name":item["name"],
                "arguments":item["arguments"].as_str().and_then(|raw| serde_json::from_str::<Value>(raw).ok()).unwrap_or(json!({})),
            })).collect::<Vec<_>>()
        }),
        _ => unreachable!(),
    };
    let calls = calls.unwrap_or_default();
    if !calls.is_empty() {
        if protocol == "anthropic" && value["stop_reason"] == "max_tokens" {
            bail!("模型在工具调用处达到输出上限，请提高输出上限");
        }
        let normalized = calls
            .into_iter()
            .map(|call| {
                (
                    call["id"].as_str().unwrap_or_default().to_owned(),
                    call["name"].as_str().unwrap_or_default().to_owned(),
                    call["arguments"].clone(),
                )
            })
            .collect();
        return Ok(Round::Tools { calls: normalized });
    }
    // 无工具调用 → 终态（复用现有文本抽取与未完成原因诊断）
    match response(protocol, value) {
        Ok(result) => Ok(Round::Done {
            text: result["text"].as_str().unwrap_or_default().to_owned(),
            usage: (
                result["usage"]["input_tokens"].as_i64().unwrap_or(0),
                result["usage"]["output_tokens"].as_i64().unwrap_or(0),
            ),
        }),
        Err(error) => Err(error),
    }
}

/// 把一次工具执行结果按协议追加进 transcript。
fn append_round(
    protocol: &str,
    transcript: &mut Vec<Value>,
    calls: &[(String, String, Value)],
    results: &[Value],
) {
    match protocol {
        "chat_completions" => {
            transcript.push(json!({
                "role":"assistant",
                "tool_calls":calls.iter().map(|(id,name,arguments)| json!({
                    "id":id,"type":"function","function":{"name":name,"arguments":arguments.to_string()}
                })).collect::<Vec<_>>()
            }));
            for ((id, _, _), result) in calls.iter().zip(results) {
                transcript
                    .push(json!({"role":"tool","tool_call_id":id,"content":result.to_string()}));
            }
        }
        "anthropic" => {
            transcript.push(json!({
                "role":"assistant",
                "content":calls.iter().map(|(id,name,input)| json!({"type":"tool_use","id":id,"name":name,"input":input})).collect::<Vec<_>>()
            }));
            transcript.push(json!({
                "role":"user",
                "content":calls.iter().zip(results).map(|((id,_,_),result)| json!({"type":"tool_result","tool_use_id":id,"content":result.to_string()})).collect::<Vec<_>>()
            }));
        }
        "responses" => {
            transcript.extend(calls.iter().map(|(id,name,arguments)| json!({
                "type":"function_call","call_id":id,"name":name,"arguments":arguments.to_string()
            })));
            transcript.extend(calls.iter().zip(results).map(|((id, _, _), result)| {
                json!({
                    "type":"function_call_output","call_id":id,"output":result.to_string()
                })
            }));
        }
        _ => unreachable!(),
    }
}

fn response(protocol: &str, value: &Value) -> anyhow::Result<Value> {
    let (text, input, output) = match protocol {
        "responses" => {
            if value["status"] != "completed" {
                bail!("模型未完成输出，请调整输出上限或输入长度");
            }
            let text = value["output"]
                .as_array()
                .context("模型返回格式无效")?
                .iter()
                .filter(|item| item["type"] == "message")
                .flat_map(|item| item["content"].as_array().into_iter().flatten())
                .filter(|part| part["type"] == "output_text")
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
            (
                text,
                &value["usage"]["input_tokens"],
                &value["usage"]["output_tokens"],
            )
        }
        "chat_completions" => {
            if value["choices"][0]["finish_reason"] != "stop" {
                bail!("模型未完成文本输出，请检查输出上限");
            }
            (
                value["choices"][0]["message"]["content"]
                    .as_str()
                    .context("模型没有返回文本")?
                    .into(),
                &value["usage"]["prompt_tokens"],
                &value["usage"]["completion_tokens"],
            )
        }
        "anthropic" => {
            match value["stop_reason"].as_str() {
                Some("end_turn" | "stop_sequence") => {}
                Some("max_tokens") => bail!(
                    "模型达到输出上限（stop_reason=max_tokens），请在后台模型配置中提高输出上限后重试"
                ),
                Some(reason) => bail!("模型未完成文本输出（stop_reason={reason}）"),
                None => bail!("模型响应缺少 stop_reason，请检查接口的 Anthropic 协议兼容性"),
            }
            let text = value["content"]
                .as_array()
                .context("模型返回格式无效")?
                .iter()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
            (
                text,
                &value["usage"]["input_tokens"],
                &value["usage"]["output_tokens"],
            )
        }
        _ => unreachable!(),
    };
    if text.trim().is_empty() {
        bail!("模型返回空文本");
    }
    Ok(json!({"text":text,"usage":{"input_tokens":input,"output_tokens":output}}))
}

/// 单次模型请求：流式经 tap 旁路消费 SSE（增量进任务日志）并重建等效响应；
/// 非流式保留 429/5xx 重试。
async fn model_call(
    app: &App,
    ctx: &tasks::Context,
    profile: &Profile,
    address: &str,
    headers: &[(String, String)],
    body: &Value,
    stream: bool,
) -> anyhow::Result<Value> {
    if stream {
        // 部分 SSE 网关在缺少 Accept 头时提前断流
        let mut headers = headers.to_vec();
        headers.push(("Accept".into(), "text/event-stream".into()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let consumer = consume_stream(&mut rx, ctx, &profile.protocol);
        let request = app.network.request_tap(
            address,
            "POST",
            &headers,
            Some(serde_json::to_vec(body)?),
            None,
            Duration::from_secs(300),
            true,
            2 * 1024 * 1024,
            &ctx.stop,
            Some(tx),
        );
        let (accumulated, outcome) = tokio::join!(consumer, request);
        let acc = accumulated?;
        let (status, _) = outcome?;
        if !(200..300).contains(&status) {
            bail!("模型服务返回 HTTP {status}，请检查配置或额度");
        }
        return reassemble(&profile.protocol, &acc.events);
    }
    for attempt in 0..3 {
        let (status, bytes) = app
            .network
            .request(
                address,
                "POST",
                headers,
                Some(serde_json::to_vec(body)?),
                None,
                Duration::from_secs(120),
                true,
                2 * 1024 * 1024,
                &ctx.stop,
            )
            .await?;
        if (status == 429 || (500..600).contains(&status)) && attempt < 2 {
            tokio::select! { _=ctx.stop.cancelled()=>bail!("任务已取消"), _=tokio::time::sleep(Duration::from_secs(2 << attempt))=>{} }
            continue;
        }
        if !(200..300).contains(&status) {
            bail!("模型服务返回 HTTP {status}，请检查配置或额度");
        }
        return serde_json::from_slice(&bytes).context("模型服务没有返回 JSON");
    }
    unreachable!()
}

/// 流式累积：SSE 行解析、增量文本节流进任务日志、完整事件收集。
struct StreamAccum {
    line: String,
    events: Vec<Value>,
    pending: String,
}

async fn consume_stream(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    ctx: &tasks::Context,
    protocol: &str,
) -> anyhow::Result<StreamAccum> {
    let mut acc = StreamAccum {
        line: String::new(),
        events: Vec::new(),
        pending: String::new(),
    };
    while let Some(chunk) = rx.recv().await {
        if ctx.stop.is_cancelled() {
            bail!("任务已取消");
        }
        acc.line.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(position) = acc.line.find('\n') {
            let line: String = acc.line.drain(..=position).collect();
            let Some(payload) = line
                .trim_end_matches(['\r', '\n'])
                .strip_prefix("data:")
                .map(str::trim)
            else {
                continue;
            };
            if payload.is_empty() || payload == "[DONE]" {
                continue;
            }
            let Ok(event) = serde_json::from_str::<Value>(payload) else {
                continue;
            };
            if let Some(delta) = stream_delta(protocol, &event) {
                acc.pending.push_str(delta);
            }
            acc.events.push(event);
            if acc.pending.chars().count() >= 240 {
                let flush = std::mem::take(&mut acc.pending);
                ctx.log(&format!("{flush}\n")).await?;
            }
        }
    }
    if !acc.pending.trim().is_empty() {
        let flush = std::mem::take(&mut acc.pending);
        ctx.log(&format!("{flush}\n")).await?;
    }
    Ok(acc)
}

/// 各协议流式事件的文本增量。
fn stream_delta<'a>(protocol: &str, event: &'a Value) -> Option<&'a str> {
    match protocol {
        "responses" => (event["type"] == "response.output_text.delta")
            .then(|| event["delta"].as_str())
            .flatten(),
        "chat_completions" => event["choices"][0]["delta"]["content"].as_str(),
        "anthropic" => (event["type"] == "content_block_delta"
            && event["delta"]["type"] == "text_delta")
            .then(|| event["delta"]["text"].as_str())
            .flatten(),
        _ => None,
    }
}

/// 把流式事件序列重建为等效的非流式响应，供 response()/round() 统一解析。
fn reassemble(protocol: &str, events: &[Value]) -> anyhow::Result<Value> {
    match protocol {
        "responses" => {
            let completed = events
                .iter()
                .find(|event| event["type"] == "response.completed")
                .context("模型流式响应缺少完成事件")?;
            Ok(completed["response"].clone())
        }
        "chat_completions" => {
            let mut text = String::new();
            let mut finish = Value::Null;
            let mut usage = json!({"prompt_tokens": 0, "completion_tokens": 0});
            let mut tools: Vec<Value> = Vec::new();
            for event in events {
                let choice = &event["choices"][0];
                if let Some(delta) = choice["delta"]["content"].as_str() {
                    text.push_str(delta);
                }
                if let Some(reason) = choice["finish_reason"].as_str() {
                    finish = json!(reason);
                }
                if event["usage"].is_object() {
                    usage = event["usage"].clone();
                }
                for call in choice["delta"]["tool_calls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    let index = call["index"].as_u64().unwrap_or(0) as usize;
                    while tools.len() <= index {
                        tools.push(json!({"id":"","type":"function","function":{"name":"","arguments":""}}));
                    }
                    let slot = &mut tools[index];
                    if let Some(id) = call["id"].as_str() {
                        slot["id"] = json!(id);
                    }
                    if let Some(name) = call["function"]["name"].as_str() {
                        slot["function"]["name"] = json!(name);
                    }
                    if let Some(part) = call["function"]["arguments"].as_str() {
                        let joined = format!(
                            "{}{}",
                            slot["function"]["arguments"].as_str().unwrap_or_default(),
                            part
                        );
                        slot["function"]["arguments"] = json!(joined);
                    }
                }
            }
            let mut message =
                json!({"content": if text.is_empty() { Value::Null } else { json!(text) }});
            if !tools.is_empty() {
                message["tool_calls"] = json!(tools);
            }
            Ok(json!({"choices":[{"finish_reason":finish,"message":message}],"usage":usage}))
        }
        "anthropic" => {
            let mut text = String::new();
            let mut blocks: Vec<(usize, Value, String)> = Vec::new();
            let mut stop_reason = Value::Null;
            let mut usage = json!({"input_tokens": 0, "output_tokens": 0});
            for event in events {
                match event["type"].as_str() {
                    Some("message_start") => {
                        if event["message"]["usage"].is_object() {
                            usage["input_tokens"] =
                                event["message"]["usage"]["input_tokens"].clone();
                        }
                    }
                    Some("content_block_start") => {
                        let block = &event["content_block"];
                        if block["type"] == "tool_use" {
                            blocks.push((
                                event["index"].as_u64().unwrap_or(0) as usize,
                                block.clone(),
                                String::new(),
                            ));
                        }
                    }
                    Some("content_block_delta") => {
                        if event["delta"]["type"] == "text_delta"
                            && let Some(part) = event["delta"]["text"].as_str()
                        {
                            text.push_str(part);
                        }
                        if event["delta"]["type"] == "input_json_delta" {
                            let index = event["index"].as_u64().unwrap_or(0) as usize;
                            if let Some(slot) = blocks.iter_mut().find(|(i, _, _)| *i == index) {
                                slot.2.push_str(
                                    event["delta"]["partial_json"].as_str().unwrap_or_default(),
                                );
                            }
                        }
                    }
                    Some("message_delta") => {
                        if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                            stop_reason = json!(reason);
                        }
                        if event["usage"]["output_tokens"].is_i64() {
                            usage["output_tokens"] = event["usage"]["output_tokens"].clone();
                        }
                    }
                    _ => {}
                }
            }
            let mut content = vec![json!({"type":"text","text":text})];
            for (_, mut block, input) in blocks {
                block["input"] = serde_json::from_str::<Value>(&input).unwrap_or(json!({}));
                content.push(block);
            }
            Ok(json!({"stop_reason":stop_reason,"content":content,"usage":usage}))
        }
        _ => unreachable!(),
    }
}

/// 工具执行桥：宿主把归一化工具调用交给插件执行，取回 JSON 结果。
#[async_trait::async_trait]
pub trait ToolBridge: Send {
    async fn execute(&mut self, name: &str, arguments: &Value) -> anyhow::Result<Value>;
}

/// 带工具回调的生成：模型请求工具时经 bridge 交插件执行，结果回填后继续，
/// 直到模型给出终态文本（最多 8 轮，防止工具循环失控）。
pub async fn generate_with_tools(
    app: &App,
    ctx: &tasks::Context,
    plugin: &str,
    params: &Value,
    bridge: &mut dyn ToolBridge,
) -> anyhow::Result<Value> {
    let id = params["profile"].as_i64().context("请选择模型配置")?;
    let instructions = params["instructions"].as_str().context("缺少分析提示词")?;
    let input = params["input"].as_str().context("缺少分析材料")?;
    let tools = params["tools"].as_array().context("缺少工具声明")?;
    let stream = params["stream"] == true;
    if instructions.len() > 20_000 || input.len() > 200_000 || input.trim().is_empty() {
        bail!("模型输入为空或超出大小限制");
    }
    if tools.is_empty() || tools.len() > 16 {
        bail!("工具声明须为 1–16 个");
    }
    for tool in tools {
        if tool["name"].as_str().is_none_or(str::is_empty)
            || tool["name"].as_str().is_some_and(|name| name.len() > 64)
            || !tool["parameters"].is_object()
        {
            bail!("工具声明需含 name 与 parameters 对象");
        }
    }
    enforce_quota(app, plugin).await?;
    let profile = sqlx::query_as::<_, Profile>("SELECT * FROM llm_profiles WHERE id=?")
        .bind(id)
        .fetch_optional(&app.db)
        .await?
        .context("模型配置不存在，请重新选择")?;
    let _slot =
        tokio::select! { _=ctx.stop.cancelled()=>bail!("任务已取消"), slot=SLOTS.acquire()=>slot? };
    ctx.check()?;
    let call_id: i64 = {
        let _guard = tokio::select! { _=ctx.stop.cancelled()=>bail!("任务已取消"), guard=app.content_lock.write()=>guard };
        sqlx::query_scalar("INSERT INTO llm_calls(profile_id,plugin,task_id,model,status) VALUES(?,?,?,?,'running') RETURNING id").bind(id).bind(plugin).bind(ctx.id).bind(&profile.model).fetch_one(&app.db).await?
    };
    ctx.log(&format!(
        "模型调用（含 {} 个工具）：{} / {}\n",
        tools.len(),
        profile.name,
        profile.model
    ))
    .await?;
    let result = async {
        let mut transcript: Vec<Value> = Vec::new();
        let mut total_input = 0i64;
        let mut total_output = 0i64;
        let mut trace: Vec<Value> = Vec::new();
        for _round_index in 0..8 {
            ctx.check()?;
            let (address, headers, body) =
                payload_round(&profile, instructions, input, Some(tools), &transcript, stream);
            let value = model_call(app, ctx, &profile, &address, &headers, &body, stream).await?;
            match round(&profile.protocol, &value)? {
                Round::Done { text, usage } => {
                    total_input += usage.0;
                    total_output += usage.1;
                    return Ok(json!({
                        "text": text,
                        "model": profile.model,
                        "usage": {"input_tokens": total_input, "output_tokens": total_output},
                        "tool_trace": trace,
                    }));
                }
                Round::Tools { calls } => {
                    total_input += value["usage"]["input_tokens"].as_i64().or(value["usage"]["prompt_tokens"].as_i64()).unwrap_or(0);
                    total_output += value["usage"]["output_tokens"].as_i64().or(value["usage"]["completion_tokens"].as_i64()).unwrap_or(0);
                    let mut results = Vec::new();
                    for (tool_call_id, name, arguments) in &calls {
                        ctx.log(&format!("工具调用 {name}({arguments})\n")).await?;
                        let result = match bridge.execute(name, arguments).await {
                            Ok(value) => value,
                            Err(error) => json!({"error": error.to_string()}),
                        };
                        trace.push(json!({"id":tool_call_id,"name":name,"arguments":arguments,"result":result}));
                        results.push(result);
                    }
                    append_round(&profile.protocol, &mut transcript, &calls, &results);
                }
            }
        }
        bail!("工具调用轮次超过 8 轮上限，模型可能陷入循环");
    }
    .await;
    let status = if result.is_ok() {
        "succeeded"
    } else if ctx.stop.is_cancelled() {
        "cancelled"
    } else {
        "failed"
    };
    let usage = result.as_ref().ok().map(|value: &Value| &value["usage"]);
    let _guard = app.content_lock.write().await;
    sqlx::query("UPDATE llm_calls SET status=?,input_tokens=?,output_tokens=? WHERE id=?")
        .bind(status)
        .bind(usage.and_then(|value| value["input_tokens"].as_i64()))
        .bind(usage.and_then(|value| value["output_tokens"].as_i64()))
        .bind(call_id)
        .execute(&app.db)
        .await?;
    result
}

pub async fn generate(
    app: &App,
    ctx: &tasks::Context,
    plugin: &str,
    params: &Value,
) -> anyhow::Result<Value> {
    let id = params["profile"].as_i64().context("请选择模型配置")?;
    let instructions = params["instructions"].as_str().context("缺少分析提示词")?;
    let input = params["input"].as_str().context("缺少分析材料")?;
    let stream = params["stream"] == true;
    if instructions.len() > 20_000 || input.len() > 200_000 || input.trim().is_empty() {
        bail!("模型输入为空或超出大小限制");
    }
    enforce_quota(app, plugin).await?;
    let profile = sqlx::query_as::<_, Profile>("SELECT * FROM llm_profiles WHERE id=?")
        .bind(id)
        .fetch_optional(&app.db)
        .await?
        .context("模型配置不存在，请重新选择")?;
    let _slot =
        tokio::select! { _=ctx.stop.cancelled()=>bail!("任务已取消"), slot=SLOTS.acquire()=>slot? };
    ctx.check()?;
    let call_id: i64 = {
        let _guard = tokio::select! { _=ctx.stop.cancelled()=>bail!("任务已取消"), guard=app.content_lock.write()=>guard };
        sqlx::query_scalar("INSERT INTO llm_calls(profile_id,plugin,task_id,model,status) VALUES(?,?,?,?,'running') RETURNING id").bind(id).bind(plugin).bind(ctx.id).bind(&profile.model).fetch_one(&app.db).await?
    };
    ctx.log(&format!("模型调用：{} / {}\n", profile.name, profile.model))
        .await?;
    let result = async {
        let (address, headers, body) =
            payload_round(&profile, instructions, input, None, &[], stream);
        let value = model_call(app, ctx, &profile, &address, &headers, &body, stream).await?;
        let mut result = response(&profile.protocol, &value)?;
        result["model"] = json!(profile.model);
        Ok(result)
    }
    .await;
    let status = if result.is_ok() {
        "succeeded"
    } else if ctx.stop.is_cancelled() {
        "cancelled"
    } else {
        "failed"
    };
    let usage = result.as_ref().ok().map(|value: &Value| &value["usage"]);
    let _guard = app.content_lock.write().await;
    sqlx::query("UPDATE llm_calls SET status=?,input_tokens=?,output_tokens=? WHERE id=?")
        .bind(status)
        .bind(usage.and_then(|value| value["input_tokens"].as_i64()))
        .bind(usage.and_then(|value| value["output_tokens"].as_i64()))
        .bind(call_id)
        .execute(&app.db)
        .await?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_rounds_normalize_across_protocols() {
        let profile = Profile {
            id: 1,
            name: "t".into(),
            protocol: "anthropic".into(),
            base_url: "https://example.org/v1".into(),
            api_key: "k".into(),
            model: "m".into(),
            max_tokens: 1024,
        };
        let tools = [
            json!({"name":"lookup","description":"查数据","parameters":{"type":"object","properties":{"q":{"type":"string"}}}}),
        ];
        // anthropic：工具声明转 input_schema；工具轮解析 tool_use；结果以 tool_result 回填
        let (_, _, body) = payload_round(&profile, "sys", "ask", Some(&tools), &[], false);
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
        let parsed = round(
            "anthropic",
            &json!({
                "stop_reason":"tool_use",
                "content":[{"type":"tool_use","id":"t1","name":"lookup","input":{"q":"x"}}],
                "usage":{"input_tokens":10,"output_tokens":4}
            }),
        )
        .unwrap();
        match parsed {
            Round::Tools { calls } => {
                assert_eq!((calls[0].0.as_str(), calls[0].1.as_str()), ("t1", "lookup"))
            }
            _ => panic!("应解析为工具轮"),
        }
        let mut transcript = Vec::new();
        append_round(
            "anthropic",
            &mut transcript,
            &[("t1".into(), "lookup".into(), json!({"q":"x"}))],
            &[json!({"answer":42})],
        );
        assert_eq!(transcript[0]["content"][0]["type"], "tool_use");
        assert_eq!(transcript[1]["content"][0]["tool_use_id"], "t1");
        // chat_completions：function.tool_calls + role:tool；工具轮 finish_reason 不再走文本校验
        let cc = round("chat_completions", &json!({
            "choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[
                {"id":"c1","type":"function","function":{"name":"lookup","arguments":"{\"q\":\"y\"}"}}]}}],
            "usage":{"prompt_tokens":5,"completion_tokens":3}
        })).unwrap();
        match cc {
            Round::Tools { calls } => assert_eq!(calls[0].2["q"], "y"),
            _ => panic!(),
        };
        let mut transcript = Vec::new();
        append_round(
            "chat_completions",
            &mut transcript,
            &[("c1".into(), "lookup".into(), json!({"q":"y"}))],
            &[json!("ok")],
        );
        assert_eq!(transcript[1]["role"], "tool");
        assert_eq!(transcript[1]["tool_call_id"], "c1");
        // responses：function_call 项与 function_call_output 回填
        let resp = round(
            "responses",
            &json!({
                "status":"completed",
                "output":[{"type":"function_call","call_id":"r1","name":"lookup","arguments":"{}"}],
                "usage":{"input_tokens":7,"output_tokens":2}
            }),
        )
        .unwrap();
        match resp {
            Round::Tools { calls } => assert_eq!(calls[0].0, "r1"),
            _ => panic!(),
        };
        let mut transcript = Vec::new();
        append_round(
            "responses",
            &mut transcript,
            &[("r1".into(), "lookup".into(), json!({}))],
            &[json!({"done":true})],
        );
        assert_eq!(transcript[1]["type"], "function_call_output");
        // 终态轮仍走文本抽取
        match round("responses", &json!({
            "status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"答案"}]}],
            "usage":{"input_tokens":1,"output_tokens":1}
        })).unwrap() {
            Round::Done { text, usage } => { assert_eq!(text, "答案"); assert_eq!(usage, (1, 1)); }
            _ => panic!(),
        }
    }

    #[test]
    fn stream_events_reassemble_into_plain_responses() {
        // chat_completions：文本 + 工具增量按 index 拼接 + usage 尾包
        let events = [
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"lookup","arguments":"{\"q\""}}]}}]}),
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":":\"x\"}"}}]}}]}),
            json!({"choices":[{"delta":{"content":"最终"},"finish_reason":"tool_calls"}]}),
            json!({"choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
        ];
        let value = reassemble("chat_completions", &events).unwrap();
        let parsed = round("chat_completions", &value).unwrap();
        match parsed {
            Round::Tools { calls } => {
                assert_eq!(calls[0].0, "c1");
                assert_eq!(calls[0].2["q"], "x");
            }
            _ => panic!("工具增量应拼接为工具轮"),
        }
        assert_eq!(value["usage"]["prompt_tokens"], 11);
        // 纯文本流
        let text_events = [
            json!({"choices":[{"delta":{"content":"你好"}}]}),
            json!({"choices":[{"delta":{"content":"，世界"},"finish_reason":"stop"}]}),
        ];
        let value = reassemble("chat_completions", &text_events).unwrap();
        assert_eq!(
            response("chat_completions", &value).unwrap()["text"],
            "你好，世界"
        );
        // anthropic：文本增量 + tool_use input 增量 + usage 分事件
        let fragment_q = "{\"q\":";
        let fragment_y = "\"y\"}";
        let events = [
            json!({"type":"message_start","message":{"usage":{"input_tokens":9}}}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"a1","name":"lookup"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"分析"}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":fragment_q}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":fragment_y}}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":5}}),
        ];
        let value = reassemble("anthropic", &events).unwrap();
        let parsed = round("anthropic", &value).unwrap();
        match parsed {
            Round::Tools { calls } => assert_eq!(calls[0].2["q"], "y"),
            _ => panic!(),
        }
        assert_eq!(value["usage"]["input_tokens"], 9);
        // responses：completed 事件即完整响应
        let events = [
            json!({"type":"response.output_text.delta","delta":"部分"}),
            json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"完成"}]}],"usage":{"input_tokens":3,"output_tokens":2}}}),
        ];
        let value = reassemble("responses", &events).unwrap();
        assert_eq!(response("responses", &value).unwrap()["text"], "完成");
        assert!(
            events
                .iter()
                .filter_map(|e| stream_delta("responses", e))
                .eq(["部分"])
        );
    }

    #[test]
    fn anthropic_incomplete_reasons_are_distinguished() {
        let truncated = response(
            "anthropic",
            &json!({"stop_reason":"max_tokens","content":[{"type":"text","text":"partial"}]}),
        )
        .unwrap_err()
        .to_string();
        assert!(truncated.contains("stop_reason=max_tokens"));
        assert!(truncated.contains("提高输出上限"));
        let refusal = response("anthropic", &json!({"stop_reason":"refusal"}))
            .unwrap_err()
            .to_string();
        assert!(refusal.contains("stop_reason=refusal"));
        assert!(!refusal.contains("输出上限"));
        assert!(
            response("anthropic", &json!({"content":[]}))
                .unwrap_err()
                .to_string()
                .contains("缺少 stop_reason")
        );
    }

    #[test]
    fn provider_payloads_and_completion_validation() {
        let mut profile = Profile {
            id: 1,
            name: "test".into(),
            protocol: "responses".into(),
            base_url: "https://example.org/v1".into(),
            api_key: "private".into(),
            model: "chosen-model".into(),
            max_tokens: 2048,
        };
        let (url, headers, body) = payload(&profile, "instructions", "evidence");
        assert_eq!(url, "https://example.org/v1/responses");
        assert_eq!(body["store"], false);
        assert!(headers.iter().any(|(name, _)| name == "Authorization"));
        assert_eq!(response("responses",&json!({"status":"completed","output":[{"type":"reasoning","summary":[]},{"type":"message","content":[{"type":"output_text","text":"analysis"}]}],"usage":{"input_tokens":12,"output_tokens":5}})).unwrap()["text"],"analysis");
        assert!(response("responses", &json!({"status":"incomplete","output":[]})).is_err());
        profile.protocol = "chat_completions".into();
        assert_eq!(
            payload(&profile, "instructions", "input").2["messages"][0]["role"],
            "system"
        );
        assert_eq!(response("chat_completions",&json!({"choices":[{"finish_reason":"stop","message":{"content":"ok"}}],"usage":{"prompt_tokens":9,"completion_tokens":2}})).unwrap()["usage"]["input_tokens"],9);
        assert!(
            response(
                "chat_completions",
                &json!({"choices":[{"finish_reason":"length","message":{"content":"cut"}}]})
            )
            .is_err()
        );
        profile.protocol = "anthropic".into();
        let (_, headers, body) = payload(&profile, "instructions", "input");
        assert!(headers.iter().any(|(name, _)| name == "x-api-key"));
        assert!(!headers.iter().any(|(name, _)| name == "Authorization"));
        assert_eq!(body["system"], "instructions");
        assert_eq!(response("anthropic",&json!({"stop_reason":"end_turn","content":[{"type":"text","text":"one"},{"type":"text","text":"two"}],"usage":{"input_tokens":3,"output_tokens":2}})).unwrap()["text"],"one\ntwo");
    }
}

#[cfg(test)]
mod test_connectivity {
    use super::*;
    use crate::{config::Config, database, network, plugins, tasks};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    async fn app(root: &std::path::Path, fixture: Arc<Mutex<network::TestResponses>>) -> App {
        let data = root.join("data");
        let mut client = network::Client::new(None);
        client.fixture = Some(fixture);
        let config = Config {
            data_dir: data.clone(),
            export_dir: root.join("dist"),
            frontend: std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("frontend"),
            ..Config::default()
        };
        let app = App {
            db: database::open(&data).await.unwrap(),
            tasks: tasks::open(&root.join("work")).await.unwrap(),
            network: client,
            plugins: Default::default(),
            data,
            config: Arc::new(config),
            shutdown: tokio_util::sync::CancellationToken::new(),
            password_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            media_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            content_lock: Arc::new(tokio::sync::RwLock::new(())),
        };
        plugins::migrate(&app).await.unwrap();
        app
    }

    #[tokio::test]
    async fn connectivity_test_covers_form_and_saved_profiles() {
        let root = tempfile::tempdir().unwrap();
        let fixture = Arc::new(Mutex::new(network::TestResponses::default()));
        let app = app(root.path(), fixture.clone()).await;
        {
            let mut responses = fixture.lock().unwrap();
            responses.responses.insert(
                "https://model.example/v1/responses".into(),
                json!({"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"正常"}]}],"usage":{"input_tokens":3,"output_tokens":2}}).to_string().into_bytes(),
            );
            responses.responses.insert(
                "https://model.example/v1/messages".into(),
                json!({"error":{"message":"invalid api key"}})
                    .to_string()
                    .into_bytes(),
            );
            responses
                .statuses
                .insert("https://model.example/v1/messages".into(), 401);
        }
        // 表单模式：未保存也可测
        let result = test(&app, &json!({"protocol":"responses","base_url":"https://model.example/v1","model":"m1","max_tokens":256,"api_key":"form-key"})).await.unwrap();
        assert_eq!(result["ok"], true);
        assert_eq!(result["text"], "正常");
        assert!(result["ms"].as_u64().is_some());
        // 保存后 id 直测：密钥留空回退已保存值
        let saved = save(&app, &json!({"name":"存储配置","protocol":"responses","base_url":"https://model.example/v1","model":"m1","max_tokens":256,"api_key":"stored-key"})).await.unwrap();
        test(&app, &json!({"id":saved["id"]})).await.unwrap();
        // 表单模式改地址但密钥留空 → 拒绝
        let error = test(&app, &json!({"id":saved["id"],"protocol":"responses","base_url":"https://other.example/v1","model":"m1","max_tokens":256})).await.unwrap_err();
        assert!(error.to_string().contains("重新填写 API Key"));
        // 未保存且无密钥 → 拒绝
        assert!(test(&app, &json!({"protocol":"responses","base_url":"https://model.example/v1","model":"m1","max_tokens":256})).await.is_err());
        // HTTP 401 透传
        let error = test(&app, &json!({"protocol":"anthropic","base_url":"https://model.example/v1","model":"m1","max_tokens":256,"api_key":"bad"})).await.unwrap_err();
        assert!(error.to_string().contains("HTTP 401"));
        // 2xx 但形状不符
        fixture.lock().unwrap().responses.insert(
            "https://model.example/v1/chat/completions".into(),
            json!({"unexpected":true}).to_string().into_bytes(),
        );
        let error = test(&app, &json!({"protocol":"chat_completions","base_url":"https://model.example/v1","model":"m1","max_tokens":256,"api_key":"k"})).await.unwrap_err();
        assert!(error.to_string().contains("不符合所选协议"));
        // 无效协议与缺少 id
        assert!(test(&app, &json!({"protocol":"grpc"})).await.is_err());
        assert!(test(&app, &json!({})).await.is_err());
        // 连接失败
        let error = test(&app, &json!({"protocol":"responses","base_url":"https://missing.example/v1","model":"m1","max_tokens":256,"api_key":"k"})).await.unwrap_err();
        assert!(error.to_string().contains("无法连接模型服务"));
    }
}
