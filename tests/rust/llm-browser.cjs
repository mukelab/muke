const assert = require('node:assert/strict');
const {openPage} = require('../cdp.cjs');
(async()=>{
 const base=process.argv[2], page=await openPage(base);
 const until=async(expression,attempts=200)=>{for(let i=0;i<attempts;i++){if(await page.evalJs(expression))return;await new Promise(r=>setTimeout(r,50));}throw new Error(expression+'\n'+await page.evalJs('document.body.innerText'));};
 try {
  await page.goto(base+'/admin?tab=models');
  await until('!!document.querySelector("#auth-form")');
  await page.evalJs('document.querySelector("[name=username]").value="tester";document.querySelector("[name=password]").value="Password12345";document.querySelector("#auth-form").requestSubmit()');
  await until('!!document.querySelector("[data-model-edit]")');
  await page.evalJs('document.querySelector("[data-model-edit]").click()');
  assert.equal(await page.evalJs('document.querySelector("#model-form [name=api_key]").value'),'');
  await page.evalJs('document.querySelector("#model-form [name=name]").value="Shared model";document.querySelector("#model-form").requestSubmit()');
  await until('document.querySelector("#model-list").textContent.includes("Shared model")');
  await page.evalJs('document.querySelector("#model-test").click()');
  await until('document.querySelector("#toast").textContent.includes("连通正常")');
  await page.evalJs('document.querySelector("[data-model-test]").click()');
  await until('document.querySelector("#toast").textContent.includes("连通正常")');
  await page.evalJs('document.querySelector("[data-admin-tab=plugins]").click()');
  // 新安装入口：添加插件 dialog → 本地仓库 tab → 扫描多插件仓库 → 选子目录安装
  await until('!!document.querySelector("#plugin-add")');
  await page.evalJs('document.querySelector("#plugin-add").click()');
  await until('!!document.querySelector("#plugin-install-dialog[open]")');
  await page.evalJs('[...document.querySelectorAll(".install-tab")].find(t=>t.dataset.installTab==="local").click()');
  await until('!!document.querySelector("#plugin-install-form-local input[name=source]")');
  await page.evalJs(`const f=document.querySelector('#plugin-install-form-local');f.elements.source.value=${JSON.stringify(process.argv[3])};f.querySelector('[data-scan]').click()`);
  await until('document.querySelector("#plugin-install-form-local [data-scan-status]").textContent.includes("找到 2 个插件")', 1200);
  await page.evalJs('document.querySelector("#plugin-install-form-local [name=path]").value="plugins/hello";document.querySelector("#plugin-install-form-local").requestSubmit()');
  // 安装留在本页：等实时状态显示编译完成并自动刷新列表（插件卡片出现）
  await until('!!document.querySelector(".plugin-card")',600);
  assert.deepEqual(page.errors,[]);
  console.log('PASS: model settings UI keeps keys hidden; multi-plugin scan, selection and install');
 }finally{page.close();}
})().catch(e=>{console.error(e);process.exitCode=1;});
