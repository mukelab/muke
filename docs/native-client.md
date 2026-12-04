# 原生客户端与共享接口

## 当前实现状态

Android 使用 Kotlin / Compose 原生界面。移动端导航与交互参考 Twitter，保留木刻的站点与插件能力。

已实现：动态、文章、草稿、图片上传与预览；原生评论与审核；文章历史版本；头像封面与站点设置；模型配置与连接测试；任务日志、取消、导出、备份恢复和部署配置；设备撤销；插件配置、安装、更新、同步与原生描述页面。

壁纸、RSS 订阅管理及分页条目提供内置原生描述；GitHub 项目关注 0.1.4 在独立插件仓库提供项目、预览和报告的描述。已安装的旧插件需要更新。未提供原生描述的插件仍可配置、启停和同步。第三方评论通过系统浏览器打开原站交互。没有提供全量离线内容库。

交付 APK 为可直接安装的 debug 签名测试包，允许 HTTP 连接以支持本地测试；正式 release 配置仅允许 HTTPS。首次登录填写动态后端地址，不能填写仅有静态文件的部署地址。

## 移动端界面与交互

- 底部入口：首页、搜索、通知、插件；头像侧栏进入个人主页、书签、草稿及设置。
- 首页动态 / 文章可点按或横向滑动切换，支持下拉刷新、触底加载、再次点击底部入口回到顶部。内容详情返回时保留列表滚动位置。
- 搜索支持动态 / 文章切换、键盘搜索、清空条件和最近搜索。
- 动态可点赞、取消点赞、回复、分享、复制链接、置顶和删除；文章支持分享、书签及历史版本。插件来源动态保留来源身份和原文链接。
- 发布页支持图片预览与移除、服务器字数 / 图片限制、离开时保存动态草稿。文章支持 Markdown / HTML、图片插入、正文预览及服务端草稿。请求失败保留编辑内容。
- 图片支持全屏分页、双指缩放与双击缩放。系统深色模式使用黑色背景。
- 评论遵循站点的关闭、仅文章及外部服务设置；自带评论支持指定评论回复。发送成功后才清空输入。
- 通知支持全部 / 评论筛选、未读提示、全部标为已读。它展示站点事件，不是私信系统。
- 书签、最近搜索、动态草稿和通知已读位置按站点保存在此设备；文章草稿和点赞保存在服务器。书签列表保存内容快照，打开详情时读取服务器最新内容。

本轮新增 `GET /api/v1/likes?token=…`，复用现有点赞服务以恢复客户端点赞状态。使用新 APK 时需同时部署更新后的后端。没有新增关注关系、转推或私信服务。

配置完整的 giscus 服务后，网页和 Android 的部署按钮旁显示「同步评论」。它通过 `POST /api/v1/comments/sync` 提交独立后台任务，刷新已发布内容的评论与点赞计数；失败保留上次结果。导出和部署仅使用已保存的计数，不再请求第三方评论服务；同步完成后的计数在下次部署时生效。Waline、Twikoo 和自定义 iframe 沿用页面内的评论加载，目前没有后台计数同步接口。

## 分层

```mermaid
flowchart TD
  Contract[OpenAPI + 共享设置定义] --> JS[Web 操作目录]
  Contract --> Kotlin[Android 操作目录与 DTO]
  Web[Web 页面] --> JS
  App[Compose 页面 / ViewModel] --> Kotlin
  JS --> API[统一 /api/v1]
  Kotlin --> API
  API --> Services[现有 Rust 业务处理与权限校验]
  Services --> DB[SQLite]
  DB --> Events[事务事件表]
  Events --> Replay[游标补拉 / SSE]
```

`contracts/openapi.json` 是路径、HTTP 方法和传输模型的唯一来源。后端按契约注册路由，再调用现有业务处理函数。Web 和 Android 的操作目录由 `scripts/generate-clients.py` 生成，不手工维护路径。

Android 客户端位于独立仓库 [muke-android](https://github.com/mukelab/muke-android)。`contracts/` 与生成脚本在两个仓库各存一份，修改契约后需在两边分别运行生成并提交；生成器按仓库结构自动选择输出目标（服务端仓库出 web + Rust，客户端仓库出 Kotlin）。

目前只对部分核心模型生成了完整 DTO；部分管理接口仍采用开放 JSON 对象，Android 页面也仍有动态 JSON 读取。后续应逐项补全 schema 与 DTO 使用，不能把这一阶段的生成器当作完整通用 OpenAPI SDK。

`contracts/settings.json` 统一基础站点设置的标签、类型和选项。Web 与 Android 均读取生成结果。

## 接口约定

- 新接口使用 `/api/v1`。新增可选字段保持兼容，字段删除、类型变化和语义变化应进入新主版本。
- 方法语义与 URL 规范：路径只含资源名词，不含动词。`GET` 读取；`POST` 在集合上创建或提交后台任务；`PATCH` 做单资源部分更新（置顶 `PATCH /posts/{id}`、站点设置、资料、密码、评论审核 `PATCH /comments/{id}`、部署与备份设置）；`PUT` 表达幂等的目标态设置（点赞 `PUT /posts/{id}/likes` 携带 `liked` 布尔值，服务端设为该状态而非取反）；`DELETE` 删除资源或取消进行中的操作（`DELETE /deployment` 取消部署）。
- 创建类操作返回 `201 Created`：发表评论、上传媒体，以及导出、部署、评论同步、插件安装与同步等任务提交；返回体中的 `task_id` 即任务资源标识。其余成功响应为 `200`。
- Web 使用 HttpOnly Cookie；写操作必须提交 `X-CSRF-Token`。Android 使用设备 Bearer token；业务权限校验复用同一实现。
- 旧 `/api?action=...` 暂保留（含点赞的取反语义），Web 尚未迁移的操作和外部插件仍使用它。已有契约的 Web 操作通过统一请求层走 v1。
- 内容 ID 沿用现有整数，Kotlin 使用 Long；插件和设备 ID 是字符串，不在客户端解析其含义。
- 时间沿用后端 RFC 3339 字符串。Android 详情页转换为设备时区，显示完整 `yyyy-MM-dd HH:mm`；时间线显示相对时间。
- 内容分页使用不透明 `cursor` / `next_cursor`；事件使用单调递增整数 `after`，不得混用。
- 失败响应：`{"error":{"code":"...","message":"...","request_id":"..."}}`；HTTP 状态码表示失败类别，客户端不能依赖中文文案判断逻辑。
- 上传使用 multipart；动态图片字段 `images[]`，正文中的 `keep` 表示保留的引用。文件、权限和业务约束仍由服务器验证。
- 写操作不自动做网络重试，避免重复发布；401 时只刷新一次后重试。令牌刷新若已在服务器成功而响应丢失，当前版本需要重新登录。

## 设备认证

访问令牌有效期 15 分钟，刷新令牌有效期 30 天，每次刷新原子轮换两者。数据库仅保存令牌摘要。Android 使用 Android Keystore AES-GCM 加密保存令牌。

撤销设备同时使访问和刷新令牌失效；修改密码撤销全部设备登录。服务端保留现有登录限流。生产构建仅允许 HTTPS，debug 构建允许局域网 HTTP 调试。

## 实时与后台推送

posts / articles / comments 的数据库触发器在同一事务中写入 `events`，防止内容成功但事件漏记。事件仅含资源、ID、操作和时间；当前只有管理员可读取。

后端提供游标补拉和 SSE。Android 前台每 5 秒补拉，持久保存设备游标；消息列表按最新优先分页，点击进入内容或管理页面。事件保留 30 天，超出保留期的游标会返回 `reset`，提示刷新内容。任务完成事件经任务库 outbox 转入事件表，重复投递有唯一键保护；插件管理操作也产生事件。

后台推送使用 UnifiedPush connector 3.3.6，支持无 Google Play 服务的设备。手机先安装并打开支持 UnifiedPush 的分发服务（例如 ntfy），完成该服务的连接和系统电池设置，再在木刻「头像侧栏 → 设置 → 通知与推送」允许通知、启用连接并测试。推送依赖分发服务保持可用；用户在系统中强行停止应用后需重新打开。

每个登录设备单独注册 HTTPS 端点和 Web Push 公钥，服务端使用 RFC 8291 AES128GCM 加密，只发送事件引用。网络请求沿用 SSRF 防护；失败按 30 秒至 1 小时退避重试，404 / 410 停用端点。设备撤销会级联移除订阅。Android 使用 WorkManager 注册端点、校验消息解密和设备身份、按游标去重，通知点击进入消息列表；退出登录清理订阅和通知。UI 与后台服务共用 API 实例，刷新令牌串行处理。

已在 Android 15 模拟器使用真实 ntfy 服务验证：登录、注册、进程被回收后接收加密测试通知、发布动态后的后台通知、消息入口和内容详情。未进行实体手机厂商省电策略验收。

## 原生插件描述 v1

插件在 manifest 中可增加 `native`，核心客户端按描述渲染原生列表及表单，不执行插件 JavaScript，不使用 WebView。

```json
{
  "native": {
    "version": 1,
    "pages": [{
      "id": "gallery",
      "title": "图片",
      "collection": "items",
      "title_field": "name",
      "subtitle_field": "path",
      "image_template": "/image?file={path}&thumb=1",
      "actions": [{
        "title": "删除",
        "confirm": true,
        "values": {"op": "delete"},
        "bindings": {"wall_id": "id"}
      }]
    }]
  }
}
```

- 描述通过 `/plugins/{pluginId}/native` 获取，数据通过 `/plugins/{pluginId}` 获取；不为每种客户端增加插件专用业务接口。
- 字段路径支持点分隔和数组 `*`；`collection` 指向数据列表。可选 `markdown_field` 渲染文本详情。
- 图片模板中的字段由客户端进行 URL 编码。
- `values` 是固定操作参数，`bindings` 把行字段映射到操作参数；有 bindings 的动作显示在行内，无 bindings 的动作显示在页面顶部。
- 动作表单支持 text / multiline / password / number / boolean / select；`fields` 描述 key、title、type、required、choices。
- 写操作统一提交 `/plugins/{pluginId}/actions`，权限与参数校验由插件后端负责。
- 未提供描述或版本不支持时，只提供通用插件配置管理。现有插件不会自动拥有原生内容页面。
- 原生描述的 JSON Schema 与 Rust 解析结构从共享契约生成；安装和读取时验证协议版本、字段类型、绑定、层级深度和图片模板。
- `paginated: true` 为顶层列表启用统一 `cursor` / `next_cursor` 分页。
- `children` 可嵌套显示列表；`time_field` 显示完整时间。动作 `target: "sync"` 复用同步任务接口，表单支持从模型列表选取配置。

## 开发与验证

```sh
python3 scripts/generate-clients.py
python3 scripts/generate-clients.py --check
cargo build
python3 tests/rust/mobile.py
python3 tests/rust/core.py
```

Android 的构建与 APK 产出（`app/build/outputs/apk/debug/app-debug.apk`）在 muke-android 仓库进行。登录填写动态后端地址，静态导出站点不能提供登录和管理 API。集成测试使用临时数据库与随机端口，不使用生产数据。

## 本轮界面验收（2026-12-02）

[Android 界面预览](android-ui-preview.jpg) 来自 Android 15 模拟器和独立测试数据库。

- `assembleDebug`、`testDebugUnitTest`（6 项）、`lintDebug` 通过；Lint 无错误，仍有依赖更新提示等警告。
- `generate-clients.py --check` 及 `tests/rust/mobile.py` 通过，新增覆盖点赞状态读取 / 切换和指定评论回复。
- 模拟器实际验证：登录、点赞、收藏、详情、评论回复、全屏图片入口、动态草稿保存 / 恢复 / 发布、搜索、通知已读、文章切换、个人资料入口、书签、插件入口、设置与推送入口、深色模式。
- 将测试服务端字数限制临时降低，确认发布被拒绝后正文保留；恢复限制后发布成功。滚动超过首批数据可继续加载，点击底部首页回到顶部。
- 未进行实体设备或第三方插件业务的全面验收。书签与动态草稿为本机功能，关注、转推和私信服务不在本次实现中。
