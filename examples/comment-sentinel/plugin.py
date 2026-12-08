#!/usr/bin/env python3
"""评论哨兵：订阅 comments 事件 → 流式模型评估 → 结论写存储。

演示事件快照（snapshot.text）、llm.generate 流式（stream: true）、
storage 持久化与 data 端点（native 页面消费）的完整组合。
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
            emit({"type": "tool_result", "id": reply["id"], "result": {"error": "无工具"}})
            continue
        raise RuntimeError("意外的协议消息")


host_call.sequence = 0

VERDICTS = {"normal": "正常", "suspicious": "可疑", "spam": "垃圾"}


def review(config, comment_id, text):
    profile = int(config.get("profile") or 0)
    if profile <= 0:
        return None
    result = host_call("llm.generate", {
        "profile": profile,
        "instructions": (
            "你是站点评论审核员。判断给定评论属于：normal（正常交流）、"
            "suspicious（可疑：含推广倾向、无关链接、灌水）或 spam（垃圾：广告、"
            "辱骂、恶意链接）。只输出 JSON：{\"verdict\":\"normal|suspicious|spam\",\"reason\":\"一句话理由\"}"
        ),
        "input": text,
        "stream": True,
    })
    raw = (result.get("text") or "").strip()
    # 容错提取 JSON（模型可能带前后缀）
    start, end = raw.find("{"), raw.rfind("}")
    verdict, reason = "suspicious", raw[:120] or "模型未返回结论"
    if start >= 0 and end > start:
        try:
            parsed = json.loads(raw[start:end + 1])
            verdict = VERDICTS.get(parsed.get("verdict"), "suspicious")
            reason = str(parsed.get("reason") or "")[:120]
        except ValueError:
            pass
    return {"verdict": verdict, "reason": reason}


def main():
    while True:
        message = read_line()
        if message is None:
            return
        method = message.get("method")
        try:
            if method == "check":
                emit({"type": "result", "result": {"protocol": 1, "id": "comment-sentinel", "version": "1.0.0"}})
            elif method == "sync":
                emit({"type": "result", "posts": []})
            elif method == "events":
                config = message.get("config") or {}
                events = (message.get("params") or {}).get("events") or []
                handled = 0
                for event in events:
                    if event.get("resource") != "comments" or event.get("operation") != "insert":
                        continue
                    text = ((event.get("snapshot") or {}).get("text") or "").strip()
                    if not text:
                        continue
                    comment_id = event.get("resource_id")
                    verdict = review(config, comment_id, text)
                    if verdict:
                        host_call("storage.set", {"key": f"comment:{comment_id}", "value": {
                            "id": comment_id, "text": text[:200],
                            "verdict": verdict["verdict"], "reason": verdict["reason"],
                            "event": event.get("id"),
                        }})
                        handled += 1
                emit({"type": "result", "result": {"handled": handled}})
            elif method == "data":
                stored = host_call("storage.list", {"prefix": "comment:", "limit": 200})
                items = [{
                    "id": item["value"].get("id"),
                    "title": f"[{item['value'].get('verdict')}] {item['value'].get('text', '')[:60]}",
                    "subtitle": item["value"].get("reason", ""),
                } for item in stored.get("items", [])]
                items.sort(key=lambda entry: str(entry["id"]), reverse=True)
                emit({"type": "result", "result": {"items": items}})
            elif method in ("admin", "export"):
                emit({"type": "result", "result": {}})
            else:
                emit({"type": "error", "message": f"未知方法 {method}"})
        except Exception as error:  # noqa: BLE001 - 协议层兜底
            emit({"type": "error", "message": str(error)})


if __name__ == "__main__":
    main()
