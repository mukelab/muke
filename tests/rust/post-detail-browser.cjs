const assert = require('node:assert/strict');
const {openPage} = require('../cdp.cjs');
(async () => {
 const page = await openPage(process.argv[2]);
 const until = async expression => {
  for (let i=0;i<150;i++) {
   if(await page.evalJs(expression)) return;
   await new Promise(resolve=>setTimeout(resolve,50));
  }
  throw new Error('等待超时: '+expression);
 };
 try {
  if (process.argv[3] === 'static') {
   await page.goto(process.argv[2]+'/?post=1');
   await until('!!document.querySelector(".post-detail #post-1")');
   assert.ok(await page.evalJs('document.querySelector(".post-detail").textContent.includes("详情测试 0")'));
   await page.send('Page.reload');
   await until('!!document.querySelector(".post-detail #post-1")');
   await page.evalJs('document.querySelector("[data-post-back]").click()');
   await until('!!document.querySelector("#post-list")');
   assert.equal(await page.evalJs('location.search'),'');
   await page.goto(process.argv[2]+'/?post=999999');
   await until('document.querySelector(".post-detail")?.textContent.includes("动态不存在")');
   assert.deepEqual(page.errors,[]);
   console.log('PASS: 实际静态导出站的详情直达、刷新、返回和不存在提示');
   return;
  }
  await page.goto(process.argv[2]);
  await until('document.querySelectorAll("#post-list .post").length >= 15');
  await page.evalJs('document.querySelector("#post-list .post-image").click()');
  await until('document.querySelector("#lightbox").classList.contains("open")');
  assert.equal(await page.evalJs('!!document.querySelector(".post-detail")'),false);
  await page.evalJs(`import('/assets/components/lightbox.js').then(m=>m.closeLightbox())`);
  await until('document.querySelector("#lightbox").hidden');
  await page.evalJs('document.querySelector("#post-list .post-content").click()');
  await until('!!document.querySelector(".post-detail .post-image")');
  await page.evalJs('document.querySelector(".post-detail .post-image").click()');
  await until('document.querySelector("#lightbox").classList.contains("open")');
  await page.evalJs(`import('/assets/components/lightbox.js').then(m=>m.closeLightbox())`);
  await until('document.querySelector("#lightbox").hidden');
  await page.evalJs('history.back()');
  await until('!!document.querySelector("#post-list")');
  await page.evalJs('window.scrollTo(0,document.body.scrollHeight)');
  await until('document.querySelectorAll("#post-list .post").length >= 30');
  const original = await page.evalJs(`(() => {
   const card=document.querySelectorAll('#post-list .post')[20];
   card.scrollIntoView({block:'center'});
   window.savedPostList=document.querySelector('#post-list');
   window.savedPostId=card.dataset.postDetail;
   const result={text:card.querySelector('.post-content').textContent,scroll:window.scrollY};
   card.querySelector('.post-content').click();
   return result;
  })()`);
  await until('!!document.querySelector(".post-detail [data-comment-form]")');
  assert.equal(await page.evalJs('document.querySelector(".post-detail .post-content").textContent'),original.text);
  assert.equal(await page.evalJs('document.querySelector("#post-list")'),null);
  await page.evalJs(`(() => {
   const form=document.querySelector('[data-comment-form]');
   form.elements.author.value='Visitor';form.elements.content.value='详情评论测试';form.requestSubmit();
  })()`);
  await until('document.querySelector(".comment-list").textContent.includes("详情评论测试")');
  await page.evalJs('document.querySelector("[data-post-back]").click()');
  await until('!!document.querySelector("#post-list")');
  assert.ok(await page.evalJs('document.querySelector("#post-list")===window.savedPostList'));
  assert.ok(Math.abs(await page.evalJs('window.scrollY')-original.scroll)<3);
  await page.evalJs('history.forward()');
  await until('!!document.querySelector(".post-detail")');
  await until('document.querySelector(".comment-list").textContent.includes("详情评论测试")');
  await page.evalJs('history.back()');
  await until('!!document.querySelector("#post-list")');
  await page.evalJs('document.querySelector(`[data-post-detail="${window.savedPostId}"] [data-like]`).click()');
  assert.equal(await page.evalJs('!!document.querySelector(".post-detail")'),false);
  await page.evalJs('document.querySelector(`[data-post-detail="${window.savedPostId}"] [data-post-comments]`).click()');
  await until('!!document.querySelector(".post-detail")');
  await page.evalJs('history.back()');
  await until('!!document.querySelector("#post-list")');
  await page.evalJs(`(() => {const input=document.querySelector('#feed-search');input.value='详情测试 3';input.dispatchEvent(new Event('input'));})()`);
  await until('document.querySelectorAll("#post-list .post").length===11');
  await page.evalJs('document.querySelector("#post-list .post").focus()');
  await page.send('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
  await until('!!document.querySelector(".post-detail")');
  await page.send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});
  assert.ok(await page.evalJs('document.documentElement.scrollWidth<=window.innerWidth'));
  require('node:fs').writeFileSync('/tmp/muke-post-detail-mobile.png',Buffer.from((await page.send('Page.captureScreenshot',{format:'png'})).data,'base64'));
  await page.evalJs('history.back()');
  await until('!!document.querySelector("#post-list")');
  assert.equal(await page.evalJs('document.querySelector("#feed-search").value'),'详情测试 3');
  assert.equal(await page.evalJs('document.querySelectorAll("#post-list .post").length'),11);
  assert.ok(await page.evalJs('document.activeElement.matches("[data-post-detail]")'));
  await page.evalJs(`(async () => {
   const {store}=await import('/assets/lib/store.js');
   store.isStatic=true;
   Object.assign(store.state.options,{comment_provider:'giscus',giscus_repo:'test/repo',giscus_repo_id:'test',giscus_category_id:'test'});
   document.querySelector('#post-list .post-content').click();
  })()`);
  await until('!!document.querySelector(".post-detail iframe[data-giscus]")');
  assert.ok(await page.evalJs(`document.querySelector('.post-detail iframe').src.includes('term=post%3A')`));
  await page.evalJs(`document.querySelector('nav a[data-nav="articles"]').click()`);
  await until('!document.querySelector(".post-detail")');
  await page.evalJs('history.back()');
  await until('!!document.querySelector(".post-detail iframe[data-giscus]")');
  await page.goto(process.argv[2]+'/?post=1');
  await until('!!document.querySelector(".post-detail #post-1")');
  assert.ok(await page.evalJs('document.querySelector(".post-detail").textContent.includes("详情测试 0")'));
  await page.send('Page.reload');
  await until('!!document.querySelector(".post-detail #post-1")');
  await page.evalJs(`Object.defineProperty(navigator.clipboard,'writeText',{value:async text=>{window.sharedUrl=text;}});document.querySelector('.post-detail [data-share]').click()`);
  assert.equal(await page.evalJs('window.sharedUrl'),process.argv[2]+'/?post=1');
  await page.evalJs('document.querySelector("[data-post-back]").click()');
  await until('!!document.querySelector("#post-list")');
  assert.equal(await page.evalJs('location.search'),'');
  await page.goto(process.argv[2]+'/?post=999999');
  await until('document.querySelector(".post-detail")?.textContent.includes("动态不存在")');
  assert.deepEqual(page.errors,[]);
  console.log('PASS: 动态详情、评论提交、列表及位置恢复、历史导航、独立点赞、搜索、键盘与手机布局');
 } finally {page.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});
