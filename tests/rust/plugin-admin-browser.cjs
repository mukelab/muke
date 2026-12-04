const assert = require('node:assert/strict');
const {openPage} = require('../cdp.cjs');
(async()=>{
 const base=process.argv[2], page=await openPage(base);
 const until=async(expression,attempts=200)=>{for(let i=0;i<attempts;i++){if(await page.evalJs(expression))return;await new Promise(r=>setTimeout(r,50));}throw new Error(expression+'\n'+await page.evalJs('document.body.innerText'));};
 try {
  await page.goto(base+'/admin?tab=plugins');
  await until('!!document.querySelector("#auth-form")');
  await page.evalJs('document.querySelector("[name=username]").value="tester";document.querySelector("[name=password]").value="Password12345";document.querySelector("#auth-form").requestSubmit()');
  await until('!!document.querySelector("#plugin-sync-every")');
  // 工具条统计与打开页面链接
  assert.ok(await page.evalJs('/个插件 · 1 启用 ·/.test(document.querySelector(".plugin-toolbar .section-heading span").textContent)'));
  assert.equal(await page.evalJs('document.querySelectorAll(".plugin-card").length'),5);
  assert.ok(await page.evalJs('!!document.querySelector("[data-plugin=rss] .plugin-open")'));
  // 搜索过滤：无匹配空态与恢复
  await page.evalJs('(()=>{const s=document.querySelector("#plugin-search");s.value="不存在";s.dispatchEvent(new Event("input"));})();');
  await until('document.querySelector("#task-status,#admin-body") && document.body.innerText.includes("没有匹配的插件")');
  await page.evalJs('(()=>{const s=document.querySelector("#plugin-search");s.value="";s.dispatchEvent(new Event("input"));})();');
  await until('!!document.querySelector("[data-plugin=rss]")');
  // 全部同步：排队新任务并等待其成功（通过任务接口确认，SSE 自动刷新列表）
  await page.evalJs('(async()=>{const jobs=await (await fetch("/api?action=tasks")).json();window.__base=(jobs.jobs||[]).find(j=>j.kind==="plugin_sync")?.id||0;})();');
  await page.evalJs('document.querySelector("#plugin-sync-every").click()');
  await until('document.querySelector("#toast").textContent.includes("已排队 1 个插件")');
  await until('(async()=>{const jobs=await (await fetch("/api?action=tasks")).json();const job=(jobs.jobs||[]).find(j=>j.kind==="plugin_sync"&&j.id>window.__base);return !!job&&job.state==="succeeded";})()',600);
  // SSE 推送刷新有滞后：等待按钮组恢复可用而非立即断言
  await until('[...document.querySelectorAll("[data-plugin=rss] .plugin-actions button")].every(b=>!b.disabled)');
  assert.ok(await page.evalJs('[...document.querySelectorAll("[data-plugin=rss] .plugin-actions button")].every(b=>!b.disabled)'));
  assert.deepEqual(page.errors,[]);
  console.log('PASS: plugin toolbar stats/search/sync-all with live busy badges');
 }catch(e){ console.error('DBG', JSON.stringify(await page.evalJs('window.__dbg||{}'))); throw e; }finally{page.close();}
})().catch(e=>{console.error(e);process.exitCode=1;});
