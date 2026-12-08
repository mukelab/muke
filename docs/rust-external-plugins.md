# 独立插件（进程协议）

插件使用独立 Git 仓库，通过 JSON 进程协议与 MUKE 通信，无须重编译主程序或重启。默认使用 Cargo 工程；声明 `runtime: "command"` 的插件以任意语言解释器运行（sidecar 模式）。**新手从 [五分钟快速上手](plugin-quickstart.md) 开始**，Python/Node 开发者可直接用 [SDK](../sdk)（`serve()` + `host_call()` 免写协议样板）；完整参考实现见 [Python 示例](../examples/python-plugin)、[Node.js 示例](../examples/node-plugin)、[评论哨兵](../examples/comment-sentinel)与[文章摘要](../examples/article-digest)。

## 安装

后台「插件 → 安装插件」选择来源：

- **GitHub**：公开仓库地址 `https://github.com/作者/仓库`，拉取默认分支。
- **本地**：MUKE 服务机器上的 Git 仓库绝对路径，包含未提交修改，忽略 `.git/` 和 `target/`。

**官方插件**：安装面板自动读取插件索引（muke-plugins 仓库的 `plugins/index.json`，收录即被一键发现；站点设置 `plugin_index_url` 可指向自建索引）。手动安装：，选择插件子目录，再点击「编译并安装」，任务页可查看日志和取消。成功后刷新页面、填写配置并启用。更新使用「更新并重新编译」；失败或取消保留旧安装。

服务账号需能运行 Git；Cargo 插件还需要 Rust/Cargo 和 C 编译工具并访问依赖源或缓存（示例要求 Rust 1.91+，Cargo 缓存默认位于数据目录的 `runtime/plugin-cargo/`）。**command 运行时**只要求服务机器上有对应解释器（如 `python3`），安装即打包整个插件目录，无需编译。

command 运行时清单声明 `"runtime": "command"`、`"command": ["python3", "plugin.py"]`：首项为通过 PATH 查找的可执行文件名（禁含路径分隔符），其余参数禁用绝对路径与目录穿越。进程在安装目录内启动，继承 `PATH`、`HOME`、`LANG`、`TZ`。

**仅安装受信任的仓库**：构建脚本和插件拥有服务账号权限，独立进程不是权限沙箱。

## 仓库结构

复制 [示例](../examples/standalone-plugin) 到自己的仓库：

```text
Cargo.toml
Cargo.lock
plugin.json
src/main.rs
frontend/plugin.js    # 可选
frontend/plugin.css   # 可选
```

安装器执行 `cargo build --release --locked --bin <binary>`，安装程序文件和 `frontend/`。其他运行资源需嵌入程序；仓库不接受符号链接。

清单格式见 [plugin.json](../examples/standalone-plugin/plugin.json)：

- 必填 `protocol: 1`、`id`、`version`、`binary`、`name`、`methods`、`fields`。ID 与程序名以小写字母或数字开头，可含 `-`、`_`；版本为 `major.minor.patch`。
- `fields` 生成后台表单，支持 `text`、`number`、`select`；配置由主程序按插件隔离保存。
- `frontend` 声明脚本和样式；`page` 声明页面，使用时必须实现 `export`。ID 和路由不能与已有插件或核心冲突。

## 通信协议

每次调用启动一个进程，stdin 接收一行 JSON；stdout 每行输出一条 JSON 消息，日志写 stderr。最后输出一次 `result` 并正常退出。

```json
{"protocol":1,"method":"sync","params":{"all":false},"config":{"message":"你好"},"state":null}
```

`config` 是插件配置，`state` 是上次保存的私有 JSON 状态。`methods` 声明需要的方法，`check` 必须实现且无须声明。

| 方法 | 输入与返回 |
| --- | --- |
| `check` | `result` 返回与清单一致的 `protocol`、`id`、`version` |
| `sync` | `params` 为任务参数；返回 `posts`、可选 `state` 和业务 `result` |
| `data` | `params.query` 为查询参数，`params.admin` 为管理员标识；`result` 为页面数据 |
| `admin` | `params` 为管理输入；返回 `result` 和可选 `state` |
| `export` | `result` 返回公开静态数据 `{"items": ..., "meta": ...}` |
| `events` | 声明事件订阅时由主程序投递：`params.events` 为事件数组（`id`/`resource`/`resource_id`/`operation`/`created_at`）、`params.cursor` 为确认游标；成功后游标推进，失败下轮重投。事件可能重复送达，插件应按 `id` 幂等处理 |

```json
{"type":"progress","phase":"同步中","completed":1,"total":10}
{"type":"result","result":{"message":"完成"},"state":{"cursor":"next"},"posts":[{"key":"item-1","content":"正文"}]}
```

批量任务可在业务 `result` 中返回 `"summary":{"total":3,"succeeded":2,"failed":1}`，任务页据此显示完成数量与部分失败；其他结果可用 `message` 提供简短说明。

失败返回 `{"type":"error","message":"错误原因"}`。主程序收到 `result` 后会关闭 stdin，按循环实现的插件应在读到 EOF 后退出。单条消息最多 8 MB；同步最长 10 分钟，普通调用 30 秒，编译 30 分钟。取消或超时会终止进程组。

声明 `"events": ["posts", "comments", "articles"]` 订阅内容事件（须同时实现 `events` 方法）。调度器最多每 5 秒投递一次自上次游标以来的事件批次（每批最多 200 条），每条事件附带 `snapshot.text` 内容快照（500 字截断），插件无须回查站点内容。事件投递面向独立安装的进程插件；内置插件不参与。卸载插件时其命名空间存储与游标一并清除。完整示例见 [评论哨兵](../examples/comment-sentinel)：订阅评论 → 流式模型评估 → 存储结论 → 原生页面展示。

`posts` 仅供 `sync` 使用，每次最多 1000 条。必填 `key`、`content`；可选 `created_at`（RFC3339）、`link`（HTTP/HTTPS）、`meta`、`images`（最多 16 个远程图片 URL）。主程序负责图片下载、去重、删除记录与入库；失败前已提交的条目保留，同一 `key` 不会重复发布。

`state` 仅在 `sync`、`admin` 成功后保存。插件自行决定 `data`、`export` 公开哪些内容；持久化数据使用 `storage` 宿主能力。

## 宿主能力（host_call）

插件输出 `host_call` 并从 stdin 读取同 `id` 的 `host_result`。只读能力（`storage.get`、`storage.list`、`http.fetch`）任意方法可用（含 `data`/`admin`/`export` 页面）；写入（`storage.set/delete`）与模型调用（`llm.*`）要求 `sync`/`events` 等后台任务上下文。所有方法都要求清单 `capabilities` 声明对应能力，未声明即拒绝：

| 能力 | 方法与说明 |
| --- | --- |
| `llm.generate` | 模型生成，见下节 |
| `storage` | `storage.get/set/delete {key[, value]}`、`storage.list {prefix?, limit?}`：插件命名空间键值存储（单值 ≤ 256 KB，随完整备份导出），键 1–200 字符 |
| `http.fetch` | `http.fetch {url, headers?, referer?}`：GET 请求（≤ 4 MB，20 秒），返回 `{status, body}`；出站走主程序网络栈（含 SSRF 校验与插件「经代理访问」开关），允许访问本机与内网地址 |
| `content.summary` | `content.summary {article, summary}`：把摘要（≤200 字）写回指定文章的时间线卡片，草稿与不存在文章拒绝 |
| `llm.tools` | 允许在 `llm.generate` 的 `params.tools` 里声明工具（`name`/`description`/`parameters`，1–16 个）。模型请求工具时，主程序经 stdin 推送 `{"type":"tool_call","id","name","arguments"}`，插件执行后回 `{"type":"tool_result","id","result"}`（失败给 `error`）；结果回填模型继续，直到终态文本（最多 8 轮）。最终 `result.tool_trace` 携带完整调用轨迹；工具执行期间插件仍可发起普通宿主调用（如 `storage.list`） |

```json
{"type":"host_call","id":"s1","method":"storage.set","params":{"key":"seen","value":[1,2]}}
{"type":"host_result","id":"s1","result":{"ok":true}}
```

## 公共模型服务

后台「模型」管理 Responses、Chat Completions、Anthropic Messages 配置。密钥由主程序保存，插件只传模型配置 ID。

清单声明 `"capabilities": ["llm.generate"]`。请求参数可加 `"stream": true` 启用流式：生成过程的文本增量按约 240 字符节流实时写入任务日志（任务页 SSE 可见），三协议（Responses / Chat Completions / Anthropic）均支持；工具轮次同样适用。在 `sync` 中输出并刷新 stdout：

```json
{"type":"host_call","id":"analysis-1","method":"llm.generate","params":{"profile":1,"instructions":"分析要求","input":"待分析材料"}}
```

随后从 stdin 读取一行 `host_result`，按相同 `id` 关联：成功包含 `result: {"text": "…", "model": "…", "usage": {...}}`，失败包含 `error`。调用结束后继续返回插件最终结果。提示词最多 20 KB，材料最多 200 KB；页面读取和静态导出不能调用模型。

管理员可通过 `sync-plugin` 的 `params` 对象传入试运行等插件自定义任务参数。模型请求共用并发限制与任务取消，调用记录不保存密钥和提示词正文。

**配额与用量**：每个插件的配置面板带通用字段「每日模型 token 上限」（输入+输出合计，0 不限）；达到上限后当日调用被直接拒绝（不产生调用记录，拒绝原因见任务错误），次日自动恢复。后台「模型」页的「插件用量」表按插件聚合成功调用的次数与 token 消耗。

## 界面双轨定界

插件界面固定为两条轨道，**声明式描述协议不演进为通用 UI 框架**（不引入布局块、样式系统）：

| 轨道 | 形态 | 适用 |
| --- | --- | --- |
| 声明式（manifest `native` v1） | 列表/表单/详情由 Web 与 Android 原生渲染，静态导出可用 | 数据展示、管理操作、简单详情 |
| 自渲染（`frontend/plugin.js`） | 插件注册卡片渲染器与页面（web component），仅动态站 Web 生效，静态站烘焙导出结果 | 富交互、可视化、深度定制 |

选择准则：优先声明式；需要插件 JS 的能力放自渲染轨道，并在描述里为 Android 与无 JS 环境提供降级（列表/详情页）。两轨可并存：列表页声明式、详情走自渲染。

## 前端与备份

`frontend/` 发布到 `/plugins/<id>/`，通过 `MKBLOG.registerCard`、`registerPage`、`registerWidget` 扩展界面。公共模块从 `/assets/lib/` 导入。静态数据读取 `store.pluginsData[id]` 与 `store.pluginsMeta[id]`，参见示例。

无 JavaScript 页面使用导出结果的 `items.html`，静态动态卡片使用 `meta.html`；主程序会清理 HTML 后嵌入页面。

完整备份包含插件程序、前端、配置、状态与插件存储，不包含源码和编译缓存。跨架构或系统迁移后需重新编译 Cargo 插件；command 插件只需目标机器具备同版本解释器。
