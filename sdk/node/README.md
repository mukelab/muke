# muke-plugin (Node.js)

muke 插件 SDK：`serve()` 接管协议循环，`hostCall()` 用宿主能力。

## 安装

```sh
npm install github:mukelab/muke#sdk-node
```

或 package.json 依赖 `"muke-plugin": "github:mukelab/muke#directory=sdk/node"`（npm ≥ 9 支持 directory 语法）。零第三方依赖，Node ≥ 18。

## 最小示例

```js
const { serve, hostCall } = require("muke-plugin");

serve({
  id: "hello",
  version: "1.0.0",
  async sync(request) {
    const topic = (request.config || {}).topic || "今日待办";
    return { posts: [{ key: "todo-1", content: `${topic}：写一个插件 ✅` }] };
  },
  events: async () => ({ handled: 0 }),
});
```

`hostCall(method, params)` 可在任意处理函数及工具函数内使用（能力取决于 plugin.json 的 capabilities）。处理函数均为 `(request) => result`，支持 async；sync 返回 `{ posts, state? }`。
