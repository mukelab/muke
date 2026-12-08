# 五分钟写一个 muke 插件

以 Python 为例，从零到一个能跑的插件。不需要 Rust，不需要编译——插件是你机器上的一个普通脚本，muke 按需启动它、通过标准输入输出对话。

最终产物只有两个文件：`plugin.json`（声明）和 `plugin.py`（逻辑）。完整参考见 [python-demo](../examples/python-plugin)、[Node.js 版](../examples/node-plugin)与[协议手册](rust-external-plugins.md)。

## 1. 声明你的插件（plugin.json）

```json
{
  "protocol": 1,
  "runtime": "command",
  "command": ["python3", "plugin.py"],
  "id": "hello",
  "name": "我的第一个插件",
  "version": "1.0.0",
  "description": "把待办事项发成动态",
  "methods": ["sync"],
  "fields": [
    { "key": "topic", "label": "内容主题", "type": "text", "default": "今日待办" }
  ]
}
```

要点：`command` 的首项是 PATH 里的解释器（`python3`/`node`/`bash` 均可）；`fields` 会自动渲染成后台配置表单，值在每次调用时经 `config` 传给你的脚本。

## 2. 写逻辑（plugin.py）

协议就一句话：**从 stdin 读一行 JSON 请求，往 stdout 写一行 JSON 应答**。

```python
import json, sys

def emit(msg):
    sys.stdout.write(json.dumps(msg, ensure_ascii=False) + "\n")
    sys.stdout.flush()   # 必须刷新，否则主程序收不到

while True:
    line = sys.stdin.readline()
    if not line:
        break
    request = json.loads(line)
    if request["method"] == "check":          # 安装自检：报自己的身份
        emit({"type": "result",
              "result": {"protocol": 1, "id": "hello", "version": "1.0.0"}})
    elif request["method"] == "sync":          # 定时/手动同步
        topic = (request.get("config") or {}).get("topic", "今日待办")
        emit({"type": "result",
              "posts": [{"key": "todo-1",
                         "content": f"{topic}：写一个插件 ✅"}]})
```

`posts` 里的每条会变成一条动态：`key` 是去重键（同 key 不重复发布），`content` 是正文，可选 `link`、`created_at`、`images`（远程图片 URL 数组，主程序负责下载和压缩）。

## 3. 安装并运行

```sh
mkdir hello-plugin && cd hello-plugin      # 两个文件放进同一目录
git init -q .                               # 安装器需要 Git 仓库
```

后台 → 插件 → 安装插件 → 本地仓库选这个目录 → 子目录留空 → 安装。成功后启用、填配置，点「立即同步」——你的动态就出现了。任务页可看插件日志与取消。

配了 `sync` 方法的插件默认每 30 分钟同步一次（配置面板的 `sync_minutes` 可调）。

## 4. 用上宿主能力（可选）

同步过程中可以反向调用主程序——存储、HTTP 抓取、模型生成，声明即用：

```json
"capabilities": ["storage", "http.fetch", "llm.generate"]
```

```python
# 发起宿主调用，等一行 host_result
call_id = "1"
emit({"type": "host_call", "id": call_id, "method": "storage.set",
      "params": {"key": "seen", "value": [1, 2]}})
reply = json.loads(sys.stdin.readline())     # {"type":"host_result","id":"1",...}

# 调模型（流式增量实时进任务日志）
emit({"type": "host_call", "id": "2", "method": "llm.generate",
      "params": {"profile": 1, "instructions": "一句话总结",
                 "input": "……", "stream": True}})
```

## 5. 事件驱动（可选）

声明 `"events": ["posts", "comments", "articles"]` 并实现 `events` 方法，站点内容变化会成批投递给你（每条带 `snapshot.text` 内容快照）。两个现成范例：

- [评论哨兵](../examples/comment-sentinel)——新评论 → 流式模型评估 → 结论入库
- [文章摘要](../examples/article-digest)——新文章 → 摘要写回文章卡（`content.summary` 能力）

## 不想写样板？用 SDK

上面的协议循环（emit/host_call/工具回调）已封装成包：

```sh
pip install git+https://github.com/mukelab/muke#subdirectory=sdk/python   # Python ≥3.9
npm install github:mukelab/muke#sdk-node                                   # Node ≥18（或 directory=sdk/node）
```

```python
from muke_plugin import serve, host_call

def sync(request):
    result = host_call("http.fetch", {"url": (request["config"] or {}).get("fetch_url")})
    return {"posts": [{"key": "n", "content": result["body"][:60]}]}

serve(id="hello", version="1.0.0", sync=sync)
```

完整示例见 [sdk-demo](../examples/sdk-demo)（含工具回调与事件订阅）。也可以像示例那样把 `muke_plugin/` 直接随插件目录分发，零安装依赖。

## 速查

| 消息 | 方向 | 用途 |
| --- | --- | --- |
| `result` | 插件→主程序 | 方法应答（`posts` 与 `type` 平级） |
| `progress` | 插件→主程序 | 任务进度 |
| `error` | 插件→主程序 | 失败应答 |
| `host_call` / `host_result` | 双向 | 宿主能力调用 |
| `tool_call` / `tool_result` | 双向 | 模型工具回调 |

时限：单次调用 30 秒、后台任务 10 分钟、单行消息 8 MB。进程在安装目录内启动，继承 `PATH`/`HOME`。
