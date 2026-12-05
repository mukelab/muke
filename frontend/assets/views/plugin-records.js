import { api } from '../lib/api.js';
import { esc, icon, toast } from '../lib/ui.js';
import { openLightbox } from '../components/lightbox.js';
import { onViewLeave } from '../lib/lifecycle.js';

function mediaUrl(value) {
 if (typeof value !== 'string' || !value) return '';
 try {
  const url = new URL(value, location.origin);
  return ['http:', 'https:'].includes(url.protocol) ? url.href : '';
 } catch { return ''; }
}

const commonFields = {
 image:['图片','image'], images:['图片','images'], url:['链接','url'], link:['来源链接','url'],
 created_at:['创建时间','datetime'], updated_at:['更新时间','datetime'], date:['日期','date'],
 tags:['标签','tags'], detail:['说明','text'], status:['状态','text'],
 audio:['音频','audio'], video:['视频','video'], file:['附件','file']
};

function fieldHTML(type, value) {
 if (value == null || value === '') return '—';
 if (type === 'image' || type === 'images') {
  const images = type === 'images' ? value : [value];
  if (Array.isArray(images)) return images.map(image => {
   const url = mediaUrl(image?.url ?? image);
   if (!url) return '';
   return `<button type="button" data-record-image="${esc(url)}" aria-haspopup="dialog"><img src="${esc(mediaUrl(image.thumb) || url)}" alt="${esc(image.name || '查看原图')}" loading="lazy" width="80" height="80"></button>`;
  }).join('') || '—';
 }
 if (['url','file','video','audio'].includes(type)) {
  const url = mediaUrl(value.url ?? value);
  if (url && ['audio','video'].includes(type)) return `<${type} controls preload="none" src="${esc(url)}"></${type}>`;
  if (url) return `<a href="${esc(url)}" target="_blank" rel="noopener noreferrer">${esc(value.name || url)}</a>`;
 }
 if (type === 'datetime' && typeof value === 'string' && Number.isFinite(Date.parse(value)))
  return `<time datetime="${esc(value)}">${esc(new Date(value).toLocaleString('zh-CN',{hourCycle:'h23'}))}</time>`;
 if (type === 'date' && typeof value === 'string') return `<time datetime="${esc(value)}">${esc(value)}</time>`;
 if (type === 'boolean' && typeof value === 'boolean') return value ? '是' : '否';
 if (type === 'number' && typeof value === 'number') return esc(value.toLocaleString('zh-CN',{maximumFractionDigits:20}));
 if (type === 'tags' && Array.isArray(value) && value.every(tag => typeof tag === 'string')) return value.map(tag => `<span class="record-tag">${esc(tag)}</span>`).join(' ') || '—';
 if (type === 'json' || typeof value === 'object') return `<pre>${esc(JSON.stringify(value,null,2))}</pre>`;
 return esc(String(value));
}

export function recordFieldsHTML(row, definition) {
 const fields = definition?.fields || Object.keys(row).map(key => ({key}));
 return fields.filter(({key}) => !['id','content','title'].includes(key) && Object.hasOwn(row,key)).map(({key,label,type}) => {
  const value = row[key];
  const common = Object.hasOwn(commonFields,key) ? commonFields[key] : [];
  type ||= common[1] || typeof value;
  return `<dt>${esc(label || common[0] || key)}</dt><dd class="${['image','images'].includes(type) ? 'record-media' : ''}">${fieldHTML(type,value)}</dd>`;
 }).join('');
}

export function recordsHTML(plugin) {
 const collections = [...(plugin.record_collections || []), {id:'posts',label:'同步动态'}];
 return `<section id="plugin-records">
  <header class="records-heading"><a class="text-link" href="/admin?tab=plugins">‹ 返回插件</a><h1>${esc(plugin.name)} · 数据管理</h1></header>
  <div class="records-browser"><div class="records-tools">
   <div class="records-collections" role="group" aria-label="数据集合">${collections.map((c,i) => `<button type="button" data-collection="${esc(c.id)}" aria-pressed="${i===0}">${esc(c.label)}</button>`).join('')}</div>
   <form role="search" class="records-search">${icon('search')}<input type="search" name="q" maxlength="200" placeholder="搜索当前集合" aria-label="搜索当前集合"></form>
  </div><p class="records-status" role="status"></p><div data-results></div></div>
  <dialog class="records-dialog" aria-labelledby="record-heading"><div data-dialog-body></div></dialog>
 </section>`;
}

function summaryTitle(row, collection) {
 const firstLine = (row.content || '').trim().split('\n',1)[0];
 return (collection === 'posts' ? firstLine || row.title : row.title || firstLine) || `记录 #${row.id}`;
}

export function bindRecords(plugin) {
 const host = document.querySelector('#plugin-records');
 const results = host.querySelector('[data-results]');
 const status = host.querySelector('[role=status]');
 const form = host.querySelector('form');
 const dialog = host.querySelector('dialog');
 const body = dialog.querySelector('[data-dialog-body]');
 let collection = host.querySelector('[data-collection]').dataset.collection;
 let page = 0, query = '', serial = 0, timer, rows = [], selected, mode, pending = false;
 const definition = () => plugin.record_collections?.find(c => c.id === collection);
 const action = params => api('plugin-records', {id:plugin.id, collection, ...params});

 async function load() {
  const version = ++serial;
  status.textContent = '正在读取…';
  results.replaceChildren();
  try {
   const {items,more} = await action({op:'list',q:query,page});
   if (version !== serial || !host.isConnected) return;
   if (!items.length && page) { page--; return load(); }
   rows = items;
   status.textContent = items.length ? `第 ${page*25+1}–${page*25+items.length} 条` : query ? '没有匹配的记录' : '这个集合还没有记录';
   results.innerHTML = items.map((row,i) => {
    const media = row.image || row.images?.[0];
    const thumb = mediaUrl(media?.thumb || media?.url || media);
    const title = summaryTitle(row,collection);
    const caption = collection === 'posts' ? row.title : row.content;
    return `<div class="record-row">
     ${thumb ? `<button type="button" data-preview-row="${i}" aria-label="预览图片" aria-haspopup="dialog"><img class="record-thumb" src="${esc(thumb)}" loading="lazy" alt=""></button>` : ''}
     <button type="button" class="record-open" data-index="${i}" aria-haspopup="dialog">
     <span class="record-copy"><strong>${esc(title.slice(0,180))}</strong>${caption && caption !== title ? `<small>${esc(caption.slice(0,160))}</small>` : ''}</span>
     ${row.created_at ? `<small class="record-date">${fieldHTML('datetime',row.created_at)}</small>` : ''}<span aria-hidden="true">›</span></button></div>`;
   }).join('') + (page || more ? `<div class="records-pages"><button class="secondary" data-page="-1" ${page ? '' : 'disabled'}>上一页</button><span>第 ${page+1} 页</span><button class="secondary" data-page="1" ${more ? '' : 'disabled'}>下一页</button></div>` : '');
  } catch (error) {
   if (version !== serial || !host.isConnected) return;
   status.textContent = error.message;
   results.innerHTML = '<button class="secondary" data-retry>重新读取</button>';
  }
 }

 function show(nextMode) {
  mode = nextMode;
  const row = selected, title = summaryTitle(row,collection);
  let content;
  if (mode === 'edit') {
   content = `<label>${esc(definition()?.field_label || '正文')}<textarea rows="9">${esc(row.content || '')}</textarea></label><footer><button class="secondary" data-back>取消</button><button class="primary" data-write="update">保存修改</button></footer>`;
  } else if (mode === 'delete') {
   const notice = collection === 'posts' ? (row.title ? '删除后，插件同步时会跳过这条动态。如果以后点击「清空动态」，插件会忘记你删过哪些动态，之后同步时可能再次导入。' : '插件无法识别这条动态是否已经删过，下次同步时它可能再次出现。') : definition()?.delete_notice || '再次同步时是否出现，取决于此集合的同步规则。';
   content = `<p class="record-warning">${esc(notice)}</p><footer><button class="secondary" data-back>取消</button><button class="danger" data-write="delete">确认删除</button></footer>`;
  } else {
   content = `<p class="record-content">${esc(row.content || '')}</p><dl>${row.title && collection === 'posts' ? `<dt>来源键</dt><dd>${esc(row.title)}</dd>` : ''}${recordFieldsHTML(row,definition())}</dl><footer><button class="record-remove" data-record-delete>删除</button><button class="primary" data-record-edit>${icon('edit')} 编辑</button></footer>`;
  }
  body.innerHTML = `<header><h2 id="record-heading">${mode === 'delete' ? '删除记录？' : mode === 'edit' ? '编辑记录' : '记录详情'}</h2><button class="icon-button" aria-label="关闭" data-dismiss>${icon('close')}</button></header>
   <p class="record-identity">${esc(collection === 'posts' && mode === 'detail' ? '#'+row.id : title.slice(0,180))}</p>${content}<p class="form-error" role="alert"></p>`;
  if (!dialog.open) dialog.showModal();
  if (mode === 'edit') body.querySelector('textarea').focus();
  if (mode === 'delete') body.querySelector('[data-back]').focus();
 }
 function leaveEdit() {
  return mode !== 'edit' || body.querySelector('textarea').value === (selected.content || '') || window.confirm('放弃未保存的修改？');
 }
 dialog.oncancel = event => { if (pending || !leaveEdit()) event.preventDefault(); };
 body.onclick = async event => {
  const button = event.target.closest('button');
  if (!button || pending) return;
  if (button.hasAttribute('data-record-image')) {
   const pictures = [...body.querySelectorAll('[data-record-image]')];
   openLightbox(pictures.map(pic => ({src:pic.dataset.recordImage,downloadName:pic.querySelector('img').alt})), pictures.indexOf(button), button.querySelector('img'));
   return;
  }
  if (button.hasAttribute('data-dismiss')) { if (leaveEdit()) dialog.close(); return; }
  if (button.hasAttribute('data-back')) { if (leaveEdit()) show('detail'); return; }
  if (button.hasAttribute('data-record-edit')) return show('edit');
  if (button.hasAttribute('data-record-delete')) return show('delete');
  const op = button.dataset.write;
  if (!op) return;
  pending = true;
  const field = body.querySelector('textarea');
  if (field) field.readOnly = true;
  for (const control of body.querySelectorAll('button')) control.disabled = true;
  try {
   await action({op,record:selected.id,...(field && {content:field.value})});
   if (!host.isConnected) return;
   dialog.close();
   toast(op === 'delete' ? '记录已删除' : '修改已保存');
   const index = rows.indexOf(selected);
   await load();
   if (host.isConnected) results.querySelector(`[data-index="${Math.min(index,rows.length-1)}"]`)?.focus({preventScroll:true});
  } catch (error) { body.querySelector('[role=alert]').textContent = error.message; }
  finally {
   pending = false;
   if (field) field.readOnly = false;
   for (const control of body.querySelectorAll('button')) control.disabled = false;
  }
 };
 results.onclick = event => {
  const button = event.target.closest('button');
  if (!button) return;
  if (button.hasAttribute('data-preview-row')) {
   const row = rows[Number(button.dataset.previewRow)];
   const images = [row.image, ...(row.images || [])].filter(Boolean);
   const items = images.map(image => ({src:mediaUrl(image.url || image),downloadName:image.name})).filter(item => item.src);
   openLightbox(items,0,button.querySelector('img'));
   return;
  }
  if (button.hasAttribute('data-index')) { selected = rows[Number(button.dataset.index)]; show('detail'); return; }
  if (button.hasAttribute('data-page')) page += Number(button.dataset.page);
  load();
 };
 function search() {
  clearTimeout(timer);
  const value = form.elements.q.value.trim();
  if (query === value) return;
  query = value; page = 0; load();
 }
 form.onsubmit = event => { event.preventDefault(); search(); };
 form.oninput = () => { clearTimeout(timer); timer = setTimeout(search,250); };
 host.querySelector('.records-collections').onclick = event => {
  const button = event.target.closest('[data-collection]');
  if (!button || button.dataset.collection === collection) return;
  clearTimeout(timer);
  collection = button.dataset.collection; page = 0; query = ''; form.reset();
  for (const tab of host.querySelectorAll('[data-collection]')) tab.setAttribute('aria-pressed',String(tab===button));
  load();
 };
 onViewLeave(() => { clearTimeout(timer); serial++; dialog.close(); });
 load();
}
