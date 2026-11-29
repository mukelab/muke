const assert = require('node:assert/strict');
const {openPage} = require('../cdp.cjs');
(async () => {
 const base=process.argv[2];
 const page=await openPage(base);
 const until=async expression=>{
  for(let i=0;i<150;i++) {
   if(await page.evalJs(expression))return;
   await new Promise(resolve=>setTimeout(resolve,50));
  }
  throw new Error('页面等待超时: '+expression);
 };
 try {
  await page.goto(base+'/wallpapers');
  await until('document.querySelectorAll(".media-tile").length===3');
  assert.ok(await page.evalJs(`!!document.querySelector('link[href="/plugins/wallpapers/plugin.css"]')`));
  await page.evalJs(`(async () => {
   const {store} = await import('/assets/lib/store.js');
   store.state.options.gallery_batch = 1;
   document.querySelector('[data-filter=all]').click();
  })()`);
  await until('document.querySelectorAll(".media-tile").length===3');
  for (const index of [1, 2]) {
   const expected = await page.evalJs(`(() => {
    const card = document.querySelectorAll('.media-tile')[${index}];
    card.querySelector('.tile-preview').click();
    return {name: card.dataset.wallName, file: new URL(card.querySelector('img').src).searchParams.get('file')};
   })()`);
   await until('!!document.querySelector("#lightbox .lb-layer.current img") && !document.querySelector("#lightbox").classList.contains("loading")');
   const actual = await page.evalJs(`(() => {
    const img = document.querySelector('#lightbox .lb-layer.current img');
    return {name: img.alt, file: new URL(img.src).searchParams.get('file')};
   })()`);
   assert.deepEqual(actual, expected);
   await page.evalJs(`import('/assets/components/lightbox.js').then(m => m.closeLightbox())`);
  }
  await page.evalJs('document.querySelector("[data-filter=portrait]").click()');
  await until('document.querySelectorAll(".media-tile").length===1');
  assert.ok(await page.evalJs('document.querySelector(".wall-caption").textContent.includes("竖屏")'));
  await page.goto(base+'/admin');
  await until('!!document.querySelector("#auth-form")');
  await page.evalJs('document.querySelector("[name=username]").value="tester";document.querySelector("[name=password]").value="Password12345";document.querySelector("#auth-form").requestSubmit()');
  await until('!!document.querySelector("[data-admin-tab=plugins]")');
  await page.goto(base+'/wallpapers');
  await until('!!document.querySelector("#refresh-gallery")');
  await page.evalJs('document.querySelector("#refresh-gallery").click()');
  await until('document.querySelector("#toast").textContent.includes("后台任务 #")');
  assert.deepEqual(page.errors,[]);
  console.log('PASS: 壁纸图库、分类筛选和异步同步按钮');
 } finally {page.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});
