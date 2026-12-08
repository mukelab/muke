#!/usr/bin/env node
// muke 进程插件参考实现（Node.js / sidecar 运行时）。
// 协议与 Python 版一致：stdin/stdout 逐行 JSON；
// host_call 等待期间可能收到 tool_call，执行后回 tool_result 继续等待。
const readline = require("node:readline");

const write = (message) => {
  process.stdout.write(JSON.stringify(message) + "\n");
};

// 行队列：宿主可能在我们未等待时推入 tool_call，必须缓存而不是依赖监听时机
const lines = [];
let closed = false;
let wake = null;
let sequence = 0;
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

function readLine() {
  return new Promise((resolve) => {
    const take = () => resolve(lines.length ? JSON.parse(lines.shift()) : null);
    if (lines.length || closed) return take();
    wake = take;
  });
}

// 工具表：模型经工具回调请求执行时在此实现。
function runTool(name, arguments_) {
  if (name === "storage_stats") {
    return hostCall("storage.list", { prefix: arguments_.prefix || "" }).then((stored) => ({
      keys: (stored.items || []).map((item) => item.key),
    }));
  }
  return Promise.resolve({ error: `未知工具 ${name}` });
}

async function hostCall(method, params) {
  const id = `hc-${++sequence}`;
  write({ type: "host_call", id, method, params });
  for (;;) {
    const reply = await readLine();
    if (reply === null) throw new Error("宿主连接中断");
    if (reply.type === "host_result" && reply.id === id) {
      if (reply.error) throw new Error(reply.error);
      return reply.result;
    }
    if (reply.type === "tool_call") {
      write({ type: "tool_result", id: reply.id, result: await runTool(reply.name, reply.arguments || {}) });
      continue;
    }
    throw new Error("意外的协议消息");
  }
}

async function doSync(input) {
  const config = input.config || {};
  const posts = [];
  const url = config.fetch_url || "";
  if (url) {
    const result = await hostCall("http.fetch", { url });
    const body = String(result.body || "").slice(0, 60);
    await hostCall("storage.set", { key: "last_fetch", value: { status: result.status, body } });
    posts.push({ key: `fetch:${url}`, content: `抓取 ${url} → HTTP ${result.status}：${body}` });
  }
  const profile = Number(config.ai_profile || 0);
  if (profile > 0) {
    const result = await hostCall("llm.generate", {
      profile,
      instructions: "你是站点分析助手。必须先调用工具了解存储情况，再给出一句话总结。",
      input: "请总结当前插件的存储状态。",
      stream: true,
      tools: [{
        name: "storage_stats",
        description: "列出插件命名空间存储的全部键",
        parameters: { type: "object", properties: { prefix: { type: "string" } } },
      }],
    });
    const text = String(result.text || "").slice(0, 200);
    await hostCall("storage.set", { key: "ai_summary", value: { text, tools: (result.tool_trace || []).length } });
    posts.push({ key: "ai-analysis", content: `AI 分析：${text}` });
  }
  return posts;
}

async function doEvents(input) {
  const events = ((input.params || {}).events) || [];
  await hostCall("storage.set", { key: "events_seen", value: { count: events.length, last: events.length ? events[events.length - 1].id : 0 } });
  return { handled: events.length };
}

(async () => {
  for (;;) {
    const message = await readLine();
    if (message === null) return;
    const method = message.method;
    try {
      if (method === "check") {
        // 自检：插件自报协议/标识/版本，与 plugin.json 一致
        write({ type: "result", result: { protocol: 1, id: "node-demo", version: "1.0.0" } });
      } else if (method === "sync") {
        const payload = { type: "result", posts: await doSync(message) };
        write(payload);
      } else if (method === "events") {
        write({ type: "result", result: await doEvents(message) });
      } else {
        write({ type: "result", result: {} });
      }
    } catch (error) {
      write({ type: "error", message: String((error && error.message) || error) });
    }
  }
})();
