const assert = require('node:assert/strict');
const {openPage} = require('../cdp.cjs');
(async()=>{
 const base=process.argv[2], page=await openPage(base);
 const until=async expression=>{for(let i=0;i<200;i++){if(await page.evalJs(expression))return;await new Promise(resolve=>setTimeout(resolve,50));}throw new Error(expression+'\n'+await page.evalJs('document.body.innerText'));};
 try {
  await page.goto(base+'/admin?tab=publish');
  await until('!!document.querySelector("#auth-form")');
  await page.evalJs('document.querySelector("[name=username]").value="tester";document.querySelector("[name=password]").value="Password12345";document.querySelector("#auth-form").requestSubmit()');
  await until('!!document.querySelector("#sync-comments")');
  assert.ok(await page.evalJs('document.querySelector("#deploy-site").nextElementSibling.id === "sync-comments"'));
  await until('!document.querySelector("#sync-comments").disabled');
  await page.evalJs('document.querySelector("#sync-comments").click()');
  await until('document.querySelector("#comment-sync-status").textContent.includes("已更新 0 条内容") && !document.querySelector("#sync-comments").disabled');
  assert.ok(await page.evalJs('!document.querySelector("#deploy-site").disabled'));
  for (const provider of ['', 'off', 'waline', 'twikoo', 'custom', 'giscus']) {
   await page.evalJs(`(async()=>{
    const {api}=await import('/assets/lib/api.js');
    const {store}=await import('/assets/lib/store.js');
    await api('save-settings',{comment_provider:${JSON.stringify(provider)},comment_embed_url:'https://comments.example.com'});
    store.state=await api('state');
    const {admin}=await import('/assets/views/admin.js');admin();
   })()`);
   assert.equal(await page.evalJs('!!document.querySelector("#sync-comments")'),provider==='giscus');
  }
  await page.goto(base+'/admin?tab=comments');
  await until('!!document.querySelector("[name=comment_provider]")');
  assert.ok(await page.evalJs('!document.querySelector("[name=giscus_refresh_hours]")'));
  assert.deepEqual(page.errors,[]);
  console.log('PASS: manual comment sync button, configuration gating, independent background task and deployment remains enabled');
 } finally {page.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});
