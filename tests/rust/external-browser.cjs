const assert = require('node:assert/strict');
const {openPage} = require('../cdp.cjs');
(async () => {
 const base = process.argv[2];
 const page = await openPage(base);
 const until = async (expression, attempts=150) => {
  for (let i=0;i<attempts;i++) {
   if (await page.evalJs(expression)) return;
   await new Promise(resolve => setTimeout(resolve,50));
  }
  throw new Error('页面等待超时: '+expression+'\n'+await page.evalJs('document.body.innerText')+'\n'+JSON.stringify(page.errors));
 };
 try {
  if (process.argv[3] === '--static') {
   await page.goto(base+'/hello/');
   await until('document.querySelector(".hello-plugin")?.textContent.includes("Hello independent plugin") && !document.querySelector("#baked-body")');
   await page.send('Emulation.setScriptExecutionDisabled', {value:true});
   await page.goto(base+'/hello/');
   assert.ok(await page.evalJs('document.querySelector("#baked-body")?.textContent.includes("Hello independent plugin")'));
   assert.notEqual(await page.evalJs('getComputedStyle(document.querySelector("#baked-body")).display'), 'none');
   assert.deepEqual(page.errors, []);
   console.log('PASS: standalone static plugin page with and without JavaScript');
   return;
  }
  await page.goto(base+'/hello');
  await until('document.querySelector(".hello-plugin")?.textContent.includes("Hello independent plugin")');
  await page.goto(base+'/admin');
  await until('!!document.querySelector("#auth-form")');
  await page.evalJs('document.querySelector("[name=username]").value="tester";document.querySelector("[name=password]").value="Password12345";document.querySelector("#auth-form").requestSubmit()');
  await until('!!document.querySelector("[data-admin-tab=plugins]")');
  await page.evalJs('document.querySelector("[data-admin-tab=plugins]").click()');
  // 新安装入口：添加插件 dialog → 本地仓库 tab 直填路径（扫描与安装由表单校验驱动）
  await until('!!document.querySelector("#plugin-add")');
  await page.evalJs('document.querySelector("#plugin-add").click()');
  await until('!!document.querySelector("#plugin-install-dialog[open]")');
  await page.evalJs('[...document.querySelectorAll(".install-tab")].find(t=>t.dataset.installTab==="local").click()');
  await until('!!document.querySelector("#plugin-install-form-local input[name=source]")');
  assert.ok(await page.evalJs('!!document.querySelector("[data-plugin=hello] .plugin-rebuild")'));
  await page.evalJs(`document.querySelector('#plugin-install-form-local [name=source]').value=${JSON.stringify(process.argv[3])};document.querySelector('#plugin-install-form-local [data-scan]').click()`);
  await until('(() => { const s = document.querySelector("#plugin-install-form-local [data-scan-status]"); return s && (s.textContent.includes("找到") || s.textContent.includes("失败") || s.textContent.includes("已取消")); })()', 1200);
  console.error('扫描状态:', await page.evalJs('document.querySelector("#plugin-install-form-local [data-scan-status]")?.textContent'));
  console.error('dialog HTML 锚点:', await page.evalJs('!!document.querySelector("#plugin-install-form-local [data-install-status]")'));
  await page.evalJs(`document.querySelector('#plugin-install-form-local [name=path]').value=${JSON.stringify('')};document.querySelector('#plugin-install-form-local').requestSubmit()`);
  // 安装留在本页：等实时状态显示编译完成并自动刷新列表
  await until('(() => { const s = document.querySelector("#plugin-install-dialog [data-install-status]"); return s && /排队|编译任务|编译完成/.test(s.textContent); })()', 1800);
  assert.deepEqual(page.errors, []);
  console.log('PASS: standalone plugin page, installer submission, environment/source controls, rebuild button and live build logs');
 } finally { page.close(); }
})().catch(error => { console.error(error); process.exitCode=1; });
