#!/usr/bin/env python3
"""SDK 示例：用 muke-plugin 包写的完整插件。

muke_plugin/ 目录随插件分发（vendor 方式）；正式开发建议
`pip install git+https://github.com/mukelab/muke#subdirectory=sdk/python`。
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from muke_plugin import PluginError, host_call, serve  # noqa: E402


def storage_keys(args):
    """模型可调用的工具：经宿主读取插件存储。"""
    stored = host_call("storage.list", {"prefix": args.get("prefix", "")})
    return {"keys": [item["key"] for item in stored.get("items", [])]}


def sync(request):
    config = request.get("config") or {}
    posts = []
    url = config.get("fetch_url") or ""
    if url:
        result = host_call("http.fetch", {"url": url})
        host_call(
            "storage.set",
            {"key": "last_fetch", "value": {"status": result.get("status"), "body": (result.get("body") or "")[:40]}},
        )
        posts.append({"key": f"fetch:{url}", "content": f"SDK 抓取 → HTTP {result.get('status')}"})
    profile = int(config.get("ai_profile") or 0)
    if profile > 0:
        result = host_call(
            "llm.generate",
            {
                "profile": profile,
                "instructions": "先调用工具了解插件存储，再给一句话总结。",
                "input": "总结插件存储状态。",
                "stream": True,
                "tools": [{
                    "name": "storage_keys",
                    "description": "列出插件命名空间存储的全部键",
                    "parameters": {"type": "object", "properties": {"prefix": {"type": "string"}}},
                }],
            },
        )
        posts.append({"key": "ai-summary", "content": f"SDK AI：{(result.get('text') or '')[:120]}"})
    return {"posts": posts}


def events(request):
    batch = (request.get("params") or {}).get("events") or []
    host_call("storage.set", {"key": "events_seen", "value": {"count": len(batch)}})
    return {"handled": len(batch)}


def data(request):
    stored = host_call("storage.list", {"prefix": ""})
    return {"items": [{"id": item["key"], "title": item["key"]} for item in stored.get("items", [])]}


if __name__ == "__main__":
    serve(
        id="sdk-demo",
        version="1.0.0",
        sync=sync,
        events=events,
        data=data,
        admin=lambda request: {"ok": True},
        export=lambda request: {"items": []},
        tools={"storage_keys": storage_keys},
    )
