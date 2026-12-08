"""muke 插件 SDK：协议循环、宿主调用与工具回调，无样板代码。

    from muke_plugin import serve, host_call

    def sync(request):
        result = host_call("http.fetch", {"url": request["config"]["fetch_url"]})
        return {"posts": [{"key": "n", "content": result["body"][:60]}]}

    serve(id="hello", version="1.0.0", sync=sync)

零第三方依赖，Python >= 3.9。
"""
import json
import sys

__all__ = ["serve", "host_call", "PluginError"]

_current = None  # serve() 期间由 host_call 使用的请求上下文


class PluginError(Exception):
    """在处理函数内抛出即向主程序返回 error 消息。"""


def _emit(message):
    sys.stdout.write(json.dumps(message, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def _read():
    line = sys.stdin.readline()
    if not line:
        return None
    return json.loads(line)


def host_call(method, params):
    """发起宿主调用并等待结果；期间到达的 tool_call 就地转交 tool 表执行。

    可用能力取决于 plugin.json 的 capabilities 声明：storage.*、http.fetch、
    llm.generate（含 tools + stream）。失败抛 PluginError。
    """
    if _current is None:
        raise PluginError("host_call 只能在 serve() 的处理函数内使用")
    call_id = f"hc-{host_call._sequence}"
    host_call._sequence += 1
    _emit({"type": "host_call", "id": call_id, "method": method, "params": params})
    while True:
        reply = _read()
        if reply is None:
            raise PluginError("宿主连接中断")
        if reply.get("type") == "host_result" and reply.get("id") == call_id:
            if "error" in reply:
                raise PluginError(reply["error"])
            return reply.get("result")
        if reply.get("type") == "tool_call":
            handler = _current["tools"].get(reply["name"])
            if handler is None:
                result = {"error": f"未知工具 {reply['name']}"}
            else:
                try:
                    result = handler(reply.get("arguments") or {})
                except Exception as error:  # noqa: BLE001 - 工具层兜底
                    result = {"error": str(error)}
            _emit({"type": "tool_result", "id": reply["id"], "result": result})
            continue
        raise PluginError("意外的协议消息")


host_call._sequence = 0


def serve(
    id,
    version,
    check=None,
    sync=None,
    events=None,
    data=None,
    admin=None,
    export=None,
    tools=None,
):
    """运行插件协议主循环（阻塞）。

    id/version 必须与 plugin.json 一致；各处理函数按 method 分发，
    返回值即 result 内容（sync 可返回 {"posts": [...], "state": {...}}）。
    tools 为 {名称: 函数} 工具表，供模型工具回调（llm.tools 能力）使用。
    """
    global _current
    _current = {"tools": tools or {}}
    handlers = {"sync": sync, "events": events, "data": data, "admin": admin, "export": export}
    while True:
        message = _read()
        if message is None:
            return
        method = message.get("method")
        try:
            if method == "check":
                result = (check or (lambda: {"protocol": 1, "id": id, "version": version}))()
                _emit({"type": "result", "result": result})
                continue
            handler = handlers.get(method)
            if handler is None:
                _emit({"type": "error", "message": f"未实现方法 {method}"})
                continue
            outcome = handler(message)
            if method == "sync" and isinstance(outcome, dict):
                payload = dict(outcome)
                payload["type"] = "result"
                _emit(payload)
            else:
                _emit({"type": "result", "result": outcome})
        except PluginError as error:
            _emit({"type": "error", "message": str(error)})
        except Exception as error:  # noqa: BLE001 - 协议层兜底
            _emit({"type": "error", "message": f"{type(error).__name__}: {error}"})
