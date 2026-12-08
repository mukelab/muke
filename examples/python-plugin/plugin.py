#!/usr/bin/env python3
"""muke 进程插件参考实现（sidecar 运行时）。

协议：stdin/stdout 各一行 JSON。
- 入站握手：{protocol, plugin, capabilities, method, params, config, state}
- 出站：result / error / progress / host_call（等待 host_result 回复）
- 工具回调：等待 host_result 期间可能收到 tool_call —— 执行后回 tool_result 继续

宿主能力：storage.get/set/list、http.fetch、llm.generate（含工具桥）。
本示例在 sync 时：配置了 fetch_url 则经宿主抓取发文；配置了 ai_profile 则演示
「模型 → 工具(storage_stats) → 终态」的完整智能体链路。
"""
import json
import sys


def read_line():
    line = sys.stdin.readline()
    if not line:
        return None
    return json.loads(line)


def emit(message):
    sys.stdout.write(json.dumps(message, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def host_call(method, params):
    """发起宿主调用；期间可能被工具回调打断——执行工具后继续等待结果。"""
    call_id = f"hc-{host_call.sequence}"
    host_call.sequence += 1
    emit({"type": "host_call", "id": call_id, "method": method, "params": params})
    while True:
        reply = read_line()
        if reply is None:
            raise RuntimeError("宿主连接中断")
        if reply.get("type") == "host_result" and reply.get("id") == call_id:
            if "error" in reply:
                raise RuntimeError(reply["error"])
            return reply.get("result")
        if reply.get("type") == "tool_call":
            # 工具回调：模型请求执行插件工具。这里可再发起普通宿主调用。
            emit({"type": "tool_result", "id": reply["id"], "result": run_tool(reply["name"], reply.get("arguments") or {})})
            continue
        raise RuntimeError("意外的协议消息")


host_call.sequence = 0


def run_tool(name, arguments):
    """模型可调用的工具表：插件即工具的实现处。"""
    if name == "storage_stats":
        stored = host_call("storage.list", {"prefix": arguments.get("prefix", "")})
        return {"keys": [item["key"] for item in stored.get("items", [])]}
    return {"error": f"未知工具 {name}"}


def do_sync(input):
    config = input.get("config") or {}
    posts = []
    url = config.get("fetch_url", "")
    if url:
        result = host_call("http.fetch", {"url": url})
        body = (result.get("body") or "")[:60]
        host_call("storage.set", {"key": "last_fetch", "value": {"status": result.get("status"), "body": body}})
        posts.append({"key": "fetch:" + url, "content": f"抓取 {url} → HTTP {result.get('status')}：{body}"})
    profile = int(config.get("ai_profile") or 0)
    if profile > 0:
        result = host_call("llm.generate", {
            "profile": profile,
            "instructions": "你是站点分析助手。必须先调用工具了解存储情况，再给出一句话总结。",
            "input": "请总结当前插件的存储状态。",
            "stream": True,
            "tools": [{
                "name": "storage_stats",
                "description": "列出插件命名空间存储的全部键",
                "parameters": {"type": "object", "properties": {"prefix": {"type": "string"}}},
            }],
        })
        text = (result.get("text") or "")[:200]
        host_call("storage.set", {"key": "ai_summary", "value": {"text": text, "tools": len(result.get("tool_trace") or [])}})
        posts.append({"key": "ai-analysis", "content": f"AI 分析：{text}"})
    return posts


def do_events(input):
    events = (input.get("params") or {}).get("events") or []
    host_call("storage.set", {"key": "events_seen", "value": {"count": len(events), "last": events[-1]["id"] if events else 0}})
    return {"handled": len(events)}


def main():
    while True:
        message = read_line()
        if message is None:
            return
        method = message.get("method")
        try:
            if method == "check":
                # 自检要求插件自报协议/标识/版本，与 plugin.json 保持一致
                emit({"type": "result", "result": {"protocol": 1, "id": "python-demo", "version": "1.1.0"}})
            elif method == "sync":
                payload = {"posts": do_sync(message)}
                payload["type"] = "result"
                emit(payload)
            elif method == "events":
                emit({"type": "result", "result": do_events(message)})
            elif method in ("data", "admin", "export"):
                emit({"type": "result", "result": {}})
            else:
                emit({"type": "error", "message": f"未知方法 {method}"})
        except Exception as error:  # noqa: BLE001 - 协议层兜底
            emit({"type": "error", "message": str(error)})


if __name__ == "__main__":
    main()
