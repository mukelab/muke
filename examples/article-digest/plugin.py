#!/usr/bin/env python3
"""文章摘要：订阅 articles 事件 → 经宿主读取正文 → 流式模型摘要 → 写回文章。

摘要经 content.summary 宿主能力写入文章的 summary 字段，
时间线的文章卡内容区直接显示，不额外发布动态。
"""
import json
import sys
import urllib.parse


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


def digest(config, article_id, title):
    profile = int(config.get("profile") or 0)
    site = (config.get("site_url") or "").rstrip("/")
    if profile <= 0 or not site:
        return None
    query = urllib.parse.urlencode({"action": "articles", "id": article_id})
    fetched = host_call("http.fetch", {"url": f"{site}/api?{query}"})
    if fetched.get("status") != 200:
        return None  # 草稿或已删文章对访客不可见，静默跳过
    try:
        article = json.loads(fetched.get("body") or "{}").get("article") or {}
    except ValueError:
        return None
    text = (article.get("text") or article.get("content") or "")[:6000]
    if len(text) < 200:
        return None  # 短文无需摘要
    result = host_call("llm.generate", {
        "profile": profile,
        "instructions": "用一两句话概括这篇文章的核心观点，不超过 80 字，直接输出摘要正文，不要前缀。",
        "input": f"标题：{title}\n\n{text}",
        "stream": True,
    })
    summary = (result.get("text") or "").strip().splitlines()[0][:200]
    if not summary:
        return None
    host_call("content.summary", {"article": int(article_id), "summary": summary})
    host_call("storage.set", {"key": f"digest:{article_id}", "value": {"title": title, "summary": summary}})
    return summary


def main():
    while True:
        message = read_line()
        if message is None:
            return
        method = message.get("method")
        try:
            if method == "check":
                emit({"type": "result", "result": {"protocol": 1, "id": "article-digest", "version": "1.0.0"}})
            elif method == "sync":
                emit({"type": "result", "posts": []})
            elif method == "events":
                config = message.get("config") or {}
                handled = 0
                for event in (message.get("params") or {}).get("events") or []:
                    if event.get("resource") != "articles" or event.get("operation") != "insert":
                        continue
                    title = ((event.get("snapshot") or {}).get("text") or "").strip()
                    if not title:
                        continue
                    if digest(config, event.get("resource_id"), title):
                        handled += 1
                emit({"type": "result", "result": {"handled": handled}})
            elif method in ("data", "admin", "export"):
                emit({"type": "result", "result": {}})
            else:
                emit({"type": "error", "message": f"未知方法 {method}"})
        except Exception as error:  # noqa: BLE001 - 协议层兜底
            emit({"type": "error", "message": str(error)})


if __name__ == "__main__":
    main()
