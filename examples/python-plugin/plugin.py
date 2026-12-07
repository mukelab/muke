#!/usr/bin/env python3
"""muke 进程插件参考实现（sidecar 运行时）。

协议：stdin/stdout 各一行 JSON。
- 入站握手：{protocol, plugin, capabilities, method, params, config, state}
- 出站：result / error / progress / host_call（等待 host_result 回复）

宿主能力：storage.get/set/list、http.fetch（需要在 plugin.json 的
capabilities 里声明）。本示例在 sync 时把抓取结果写入存储并返回动态，
在 events 时把事件计数写入存储，作为最小但完整的行为样例。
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
    call_id = str(host_call.sequence)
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
        # 宿主不会在此阶段发别的消息；收到即视为协议错误
        raise RuntimeError("意外的协议消息")


host_call.sequence = 0


def do_sync(input):
    url = (input.get("config") or {}).get("fetch_url", "")
    if url:
        result = host_call("http.fetch", {"url": url})
        body = (result.get("body") or "")[:60]
        status = result.get("status")
        host_call("storage.set", {"key": "last_fetch", "value": {"status": status, "body": body}})
        # posts 与 state 在消息顶层与 type 平级（协议形状）
        return {
            "posts": [{"key": "fetch:" + url, "content": f"抓取 {url} → HTTP {status}：{body}"}],
            "state": {"syncs": ((input.get("state") or {}).get("syncs", 0) + 1)},
        }
    stored = host_call("storage.list", {"prefix": ""})
    keys = ", ".join(item["key"] for item in stored.get("items", [])) or "（空）"
    return {"posts": [{"key": "storage-snapshot", "content": "存储键：" + keys}]}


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
                emit({"type": "result", "result": {
                    "protocol": 1,
                    "id": "python-demo",
                    "version": "1.0.0",
                }})
            elif method == "sync":
                payload = do_sync(message)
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
