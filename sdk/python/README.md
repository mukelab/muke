# muke-plugin (Python)

muke 插件 SDK：一个 `serve()` 接管协议循环，`host_call()` 用宿主能力，写插件只剩业务函数。

## 安装

```sh
pip install git+https://github.com/mukelab/muke#subdirectory=sdk/python
```

零第三方依赖，Python ≥ 3.9。

## 最小示例

```python
from muke_plugin import serve, host_call

def sync(request):
    topic = (request.get("config") or {}).get("topic", "今日待办")
    return {"posts": [{"key": "todo-1", "content": f"{topic}：写一个插件 ✅"}]}

serve(id="hello", version="1.0.0", sync=sync)
```

## 宿主能力与工具回调

```python
from muke_plugin import serve, host_call

def storage_stats(args):
    stored = host_call("storage.list", {"prefix": args.get("prefix", "")})
    return {"keys": [item["key"] for item in stored.get("items", [])]}

def sync(request):
    result = host_call("llm.generate", {
        "profile": 1,
        "instructions": "先调用工具了解存储，再总结。",
        "input": "总结存储状态",
        "stream": True,
        "tools": [{
            "name": "storage_stats",
            "description": "列出插件存储的全部键",
            "parameters": {"type": "object", "properties": {"prefix": {"type": "string"}}},
        }],
    })
    return {"posts": [{"key": "summary", "content": result["text"]}]}

serve(id="analyst", version="1.0.0", sync=sync, events=lambda req: {"handled": 0},
      tools={"storage_stats": storage_stats})
```

处理函数签名：`handler(request)`——`request` 即握手消息（含 `config`/`state`/`params`）。在函数内抛 `PluginError` 可向主程序返回明确错误。
