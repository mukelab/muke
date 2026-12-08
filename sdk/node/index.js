// muke 插件 SDK（Node.js）：serve() 接管协议循环，hostCall() 用宿主能力。
// 零第三方依赖，Node >= 18。CommonJS：const { serve, hostCall } = require("muke-plugin");
"use strict";
const readline = require("node:readline");

const lines = [];
let closed = false;
let wake = null;
readline
  .createInterface({ input: process.stdin })
  .on("line", (line) => {
    lines.push(line);
    if (wake) { const resume = wake; wake = null; resume(); }
  })
  .on("close", () => {
    closed = true;
    if (wake) { const resume = wake; wake = null; resume(); }
  });

function read() {
  return new Promise((resolve) => {
    const take = () => resolve(lines.length ? JSON.parse(lines.shift()) : null);
    if (lines.length || closed) return take();
    wake = take;
  });
}

const write = (message) => {
  process.stdout.write(JSON.stringify(message) + "\n");
};

let current = null; // { tools }

/**
 * 发起宿主调用并等待结果；期间到达的 toolCall 就地转交工具表执行。
 * 可用能力取决于 plugin.json 的 capabilities 声明。
 */
async function hostCall(method, params) {
  if (!current) throw new Error("hostCall 只能在 serve() 的处理函数内使用");
  const id = `hc-${hostCall._sequence++}`;
  write({ type: "host_call", id, method, params });
  for (;;) {
    const reply = await read();
    if (reply === null) throw new Error("宿主连接中断");
    if (reply.type === "host_result" && reply.id === id) {
      if (reply.error) throw new Error(reply.error);
      return reply.result;
    }
    if (reply.type === "tool_call") {
      const handler = (current.tools || {})[reply.name];
      let result;
      try {
        result = handler
          ? await handler(reply.arguments || {})
          : { error: `未知工具 ${reply.name}` };
      } catch (error) {
        result = { error: String((error && error.message) || error) };
      }
      write({ type: "tool_result", id: reply.id, result });
      continue;
    }
    throw new Error("意外的协议消息");
  }
}
hostCall._sequence = 0;

/**
 * 运行插件协议主循环（返回 Promise，进程随 stdin 关闭退出）。
 * 各处理函数 (request) => result；sync 返回 { posts, state? }。
 */
async function serve(options) {
  current = { tools: options.tools || {} };
  const handlers = {
    sync: options.sync, events: options.events,
    data: options.data, admin: options.admin, export: options.export,
  };
  for (;;) {
    const message = await read();
    if (message === null) return;
    const method = message.method;
    try {
      if (method === "check") {
        const result = options.check
          ? await options.check(message)
          : { protocol: 1, id: options.id, version: options.version };
        write({ type: "result", result });
        continue;
      }
      const handler = handlers[method];
      if (!handler) {
        write({ type: "error", message: `未实现方法 ${method}` });
        continue;
      }
      const outcome = await handler(message);
      if (method === "sync" && outcome && !outcome.type) {
        write({ type: "result", ...outcome });
      } else {
        write({ type: "result", result: outcome });
      }
    } catch (error) {
      write({ type: "error", message: String((error && error.message) || error) });
    }
  }
}

module.exports = { serve, hostCall };
