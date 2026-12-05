# Rust 插件边界

内置插件通过 `Plugin` trait 接入，第三方插件使用[独立进程协议](rust-external-plugins.md)。核心只提供通用能力，插件业务留在插件仓库或目录内。

## 目录职责

| 位置 | 职责 |
| --- | --- |
| `src/plugins/mod.rs` | 插件接口、配置校验、API 分发与调度声明 |
| `src/plugins/registry.rs` | 运行时注册表与插件操作锁 |
| `src/plugins/install.rs` | 获取源码、编译、自检与安装 |
| `src/plugins/remote.rs`、`process.rs` | 独立插件协议、进程调用与取消 |
| `src/plugins/import.rs` | 通用图片下载、动态去重和事务入库 |
| `src/tasks.rs` | 持久任务队列、进度、日志、取消与恢复 |
| `frontend/` | 核心页面、公共组件和插件加载器 |
| `plugins/<id>/backend/` | 内置插件的迁移、同步、查询、媒体与导出逻辑 |
| `plugins/<id>/frontend/` | 内置插件页面、卡片和样式 |

第三方仓库独立维护 `Cargo.toml`、`plugin.json`、后端源码和可选 `frontend/`；不引用主项目 Rust 类型或数据库表。

## 接入规则

- 核心不按插件 ID 判断业务。配置字段、路由、资源、同步间隔通过清单和接口声明。
- 内置插件管理自己的业务表、解析规则和资源目录；第三方插件通过协议使用配置、JSON 状态、动态导入及公开数据接口。
- 前端按清单加载资源，通过 `MKBLOG.registerCard` / `registerPage` / `registerWidget` 注册；核心不导入具体插件脚本。
- `/plugins/<id>/` 只暴露插件前端目录。内置插件后端编译进 MUKE；独立插件程序保存在数据目录中。
- 静态导出由插件提供数据、HTML 和媒体引用，核心统一生成站点；完整备份保存插件声明的资源及独立插件安装文件。

## 任务与一致性

插件只声明任务参数、执行逻辑和同步间隔，由统一队列调度。同一插件的同步、配置和更新互斥，不同插件可并发；安装任务串行。

网络下载和编译不持有内容写锁。提交内容、切换安装及完整备份由内容锁协调；导出固定插件版本，避免更新期间混用资源。

取消会终止插件进程组并清理任务临时目录。已提交条目保留，下次同步按来源键去重；编译和自检成功后才替换旧安装。

## 后台数据管理

每个插件卡片的「数据管理」都可查询、编辑和删除该来源的同步动态。写入标准动态的内置和独立插件自动接入。编辑只更新正文；删除复用动态删除事务，并为有来源键的记录写入墓碑。

使用独立业务表或 JSON 状态的插件可在清单中增加集合，例如：

```json
"record_collections": [
  {"id":"reports","label":"更新分析","field_label":"分析正文"}
]
```

`posts` 是保留集合名。可选的 `delete_notice` 在删除确认时提示对文件等资源的影响。独立插件声明 `admin` 方法。后台经鉴权的 `POST /api/v1/plugins/{pluginId}/records` 将自定义集合分派给插件的 `admin` 方法，传入 `action: "manage_records"`、`collection` 和以下参数：

| op | 输入 | 返回 |
| --- | --- | --- |
| list | `q` 关键词，`page` 从 0 开始 | `{"items":[{"id":"稳定标识","title":"标题","content":"可编辑正文","detail":"可选说明"}],"more":false}`，每页最多 25 条，按稳定顺序排列 |
| update | `record` 为字符串 ID，`content` 为新文本 | 保存后返回成功结果 |
| delete | `record` 为字符串 ID | 删除后返回成功结果 |

插件只返回该集合允许管理员查看的字段，并负责业务校验、关联资源处理和同步时的修改保留规则。壁纸图库和独立插件 github-watch 的分析报告分别演示数据库与 JSON 状态的接入方式。

记录字段使用固定名称和类型。插件在返回结果时完成映射；以下字段只影响管理页展示，不要求修改插件的存储结构。

| 字段 | 类型 | 用途 |
| --- | --- | --- |
| `id` | string | 集合内稳定且唯一的记录标识 |
| `title`、`content`、`detail` | string | 标题、可编辑正文、可选补充说明 |
| `created_at` | string | 可选的创建时间，沿用动态时间字符串格式 |
| `image` | 媒体对象或 null | 单图；图库记录使用此字段 |
| `images` | 媒体对象数组 | 有序多图；同步动态使用此字段，无图时为 `[]` |

媒体对象沿用动态接口格式：`{"url":"/image?upload=example.webp","thumb":"/image?upload=example.webp&thumb=1","name":"封面"}`。原图 `url` 必填，缩略图 `thumb` 和替代文本 `name` 可省略，可选 `width`、`height` 为像素整数。管理页支持站内地址和 HTTP(S) 地址；点击缩略图打开原图。图片为只读预览，保存正文时不会写回媒体字段。

集合可以声明可选的 `fields` 数组来指定额外展示字段、标签与次序。例如 `"fields":[{"key":"cover","label":"封面","type":"image"},{"key":"score","label":"评分","type":"number"}]`。声明后只展示列出的附加字段；标题、稳定 ID 和正文仍由记录本身提供。省略 `fields` 时展示记录返回的其他键，因此插件只应返回允许展示的数据。

| type | JSON 值及显示方式 |
| --- | --- |
| text | 字符串，作为纯文本显示 |
| number、boolean | JSON 数字或布尔值，显示本地数字格式或「是／否」 |
| date、datetime | 日期为 YYYY-MM-DD；时间推荐 RFC3339（带时区），按浏览器本地时间显示 |
| url、file | URL 字符串或带 url、name 的对象，显示可点击的链接 |
| image、images | 单张图片或图片数组，显示可点击的缩略图 |
| audio、video | URL 字符串或带 url 的对象，显示原生播放器 |
| tags | 字符串数组，逐项显示标签 |
| json | JSON 对象或数组，缩进展示 |

类型优先取显式声明，其次按公共字段名（例如 `images`、`created_at`、`url`、`tags`），最后按 JSON 类型。未知字符串作为文本显示，空值显示「—」。只有正文可在通用编辑框里修改。
