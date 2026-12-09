import { store } from '../lib/store.js';
import { api } from '../lib/api.js';
import { icon, esc, toast, empty } from '../lib/ui.js';
import { onViewLeave } from '../lib/lifecycle.js';
import { bindPluginInstall } from './plugin-install.js';
import { recordsHTML, bindRecords } from './plugin-records.js';
import { admin } from './admin.js';

function recordsPluginId() {
 return new URLSearchParams(location.search).get('plugin');
}

export function pluginFieldHTML(f) {
  const val = esc(String(f.value ?? ''));
  if (f.type === 'select') return `<label>${esc(f.label)}<select name="${esc(f.key)}">${Object.entries(f.options || {}).map(([v, l]) => `<option value="${esc(v)}" ${String(f.value) === v ? 'selected' : ''}>${esc(l)}</option>`).join('')}</select></label>`;
  return `<label>${esc(f.label)}<input name="${esc(f.key)}" type="${f.type === 'number' ? 'number' : 'text'}" value="${val}" ${f.min !== undefined ? `min="${f.min}"` : ''} ${f.max !== undefined ? `max="${f.max}"` : ''} placeholder="${esc(f.hint || '')}"></label>`;
}
const pluginSourceBadge = pl => {
 if (!pl.installation) return '<span class="plugin-badge">内置</span>';
 const kind = pl.installation.kind === 'local' ? '本地' : 'GitHub';
 const runtime = pl.runtime === 'command' ? '脚本' : null;
 return `<span class="plugin-badge">${kind}</span>${runtime ? `<span class="plugin-badge plugin-badge-soft">${runtime}</span>` : ''}`;
};
export function pluginCardHTML(pl) {
 const lastSync = pl.last_sync ? new Date(pl.last_sync * 1000).toLocaleString('zh-CN', {year:'numeric', month:'2-digit', day:'2-digit', hour:'2-digit', minute:'2-digit', hourCycle:'h23'}) : '';
 const meta = [`已同步 ${pl.post_count} 条`, lastSync ? `上次 ${esc(lastSync)}` : null].filter(Boolean).join(' · ');
 return `<div class="panel plugin-card${pl.busy ? ' plugin-busy' : ''}" data-plugin="${esc(pl.id)}"><div class="plugin-head"><span class="avatar plugin-icon">${esc(pl.name.slice(0, 1))}</span><div class="plugin-title"><h2>${esc(pl.name)}${pl.page?.route ? ` <a class="text-link plugin-open" href="${esc(pl.page.route)}/" target="_blank" rel="noopener">打开页面 ${icon('arrow')}</a>` : ''}</h2><span class="small-label plugin-meta">${pluginSourceBadge(pl)}${pl.version ? `<span class="plugin-badge plugin-badge-soft">v${esc(pl.version)}</span>` : ''} ${meta}</span><span class="plugin-task-state small-label" role="status">${pl.busy ? esc(pl.busy) : ''}</span></div><div class="plugin-controls"><label class="switch-line"><input type="checkbox" class="plugin-enabled" ${pl.enabled ? 'checked' : ''}> <span>启用</span></label></div></div><p class="small-label plugin-desc">${esc(pl.description)}</p>${pl.last_error ? `<p class="plugin-error small-label">上次失败：${esc(pl.last_error)}</p>` : ''}<div class="plugin-actions"><button class="text-link plugin-settings" type="button">设置</button><button class="text-link plugin-sync" type="button" ${pl.methods && !pl.methods.includes('sync') ? 'hidden' : ''}>立即同步</button>${pl.installation ? '<button class="text-link plugin-rebuild" type="button">更新</button>' : ''}<details class="plugin-menu"><summary class="icon-button" aria-label="更多操作">${icon('more')}</summary><div class="plugin-menu-items"><a href="/admin?tab=plugins&amp;plugin=${encodeURIComponent(pl.id)}">数据管理</a>${pl.supports_history ? '<button class="plugin-sync-all" type="button">同步历史</button>' : ''}<button class="plugin-purge" type="button">清空动态</button><button class="plugin-remove menu-danger" type="button">移除插件</button></div></details></div></div>`;
}

export function pluginsAdminHTML() {
 if (recordsPluginId()) {
  const plugin = store.pluginsAdmin?.find(pl => pl.id === recordsPluginId() && !pl.removed);
  return plugin ? recordsHTML(plugin) : store.pluginsAdmin ? '<p>插件不存在。</p>' : '<p>正在读取插件…</p>';
 }
 if (store.pluginsAdmin === null) return '<p class="panel">正在读取插件…</p>';
 const cards = (store.pluginsAdmin || []).filter(pl => !pl.removed);
 const term = (store.pluginFilter || '').trim().toLowerCase();
 const visible = cards.filter(pl => !term || pl.name.toLowerCase().includes(term) || (pl.description || '').toLowerCase().includes(term));
 const enabled = cards.filter(pl => pl.enabled).length;
 const posts = cards.reduce((n, pl) => n + pl.post_count, 0);
 const busy = cards.some(pl => pl.busy);
 const toolbar = cards.length ? `<div class="panel plugin-toolbar"><div class="section-heading"><h2>已安装插件</h2><span class="small-label">${cards.length} 个插件 · ${enabled} 启用 · 共 ${posts} 条动态</span></div><div class="plugin-toolbar-row"><input id="plugin-search" type="search" placeholder="按名称或描述筛选…" value="${esc(store.pluginFilter || '')}" aria-label="筛选插件"><button class="secondary" id="plugin-sync-every" type="button" ${busy ? 'disabled' : ''}>全部同步</button><button class="primary" id="plugin-add" type="button">${icon('plus')} 添加插件</button><a class="text-link" href="/admin?tab=tasks">后台任务</a></div></div>` : '';
 return (cards.length ? '' : `<div class="panel plugin-toolbar"><div class="section-heading"><h2>插件</h2><span class="small-label">0 个插件</span></div><div class="plugin-toolbar-row"><button class="primary" id="plugin-add" type="button">${icon('plus')} 添加插件</button></div></div>`) + toolbar + (visible.length ? `<div class="plugins-grid" id="plugins-grid">${visible.map(pluginCardHTML).join('')}</div>` : (term ? empty('没有匹配的插件', '换个关键词试试。', 'grid') : empty('没有可用插件', '从插件市场添加，或从 GitHub / 本地仓库安装。', 'grid')));
}

export async function loadPlugins(){try{store.pluginsAdmin=(await api('plugins')).plugins;}catch{store.pluginsAdmin=[];}}

export function bindPluginsAdmin() {
 if (store.pluginsAdmin === null) {
  let active = true;
  onViewLeave(() => { active = false; });
  loadPlugins().then(() => { if (active) admin(); });
  return;
 }
 if (recordsPluginId()) {
  const plugin = store.pluginsAdmin.find(pl => pl.id === recordsPluginId() && !pl.removed);
  if (plugin) bindRecords(plugin);
  return;
 }
 const installHub = bindPluginInstall(() => { watchPluginTasks(); });
 document.querySelectorAll('#plugin-add').forEach(button => button.onclick = () => installHub?.open());
 // 菜单：点击外部关闭所有插件菜单
 document.addEventListener('click', event => {
  document.querySelectorAll('.plugin-menu[open]').forEach(menu => { if (!menu.contains(event.target)) menu.removeAttribute('open'); });
 });
 document.querySelectorAll('.plugin-card').forEach(card => {
  const id = card.dataset.plugin;
  const pl = (store.pluginsAdmin || []).find(x => x.id === id);
  const rebuild = card.querySelector('.plugin-rebuild');
  if (rebuild) rebuild.onclick = async () => {
   rebuild.disabled = true;
   try {
    const result = await api('install-plugin', {source_kind:pl.installation.kind, source:pl.installation.source, path:pl.installation.path || ''});
    toast(`更新任务 #${result.task_id} 已排队，进度见下方状态`);
    watchPluginTasks();
   } catch (error) { toast(error.message); rebuild.disabled = false; }
  };
  card.querySelector('.plugin-enabled').onchange = async e => {
   try {
    await api('save-plugin', {id, enabled: e.target.checked ? 1 : 0, values: {}});
    await loadPlugins();
    toast(e.target.checked ? '插件已启用' : '插件已停用');
   } catch (error) { toast(error.message); e.target.checked = !e.target.checked; }
  };
  card.querySelector('.plugin-purge').onclick = () => {
   store.pendingPluginPurge = id;
   const d = document.querySelector('#delete-dialog');
   d.querySelector('h2').textContent = '清空该插件的已加载动态？';
   d.querySelector('p').textContent = '将删除已同步的动态与对应图片并清除墓碑（之后可重新同步）；插件配置保留。';
   d.showModal();
  };
  card.querySelector('.plugin-settings').onclick = () => {
   const form = document.querySelector('#plugin-settings-form');
   form.dataset.plugin = id;
   document.querySelector('#plugin-settings-title').textContent = `「${pl.name}」设置`;
   document.querySelector('#plugin-settings-desc').textContent = pl.description || '';
   document.querySelector('#plugin-settings-fields').innerHTML = pl.fields.map(pluginFieldHTML).join('');
   document.querySelector('#plugin-settings-dialog').showModal();
  };
  card.querySelector('.plugin-sync').onclick = async e => {
   const b = e.currentTarget;
   b.disabled = true;
   try { const r = await api('sync-plugin', {id}); toast(`已加入后台任务 #${r.task_id}`); await loadPlugins(); admin(); }
   catch (error) { toast(error.message); } finally { b.disabled = false; }
  };
  const syncAllBtn = card.querySelector('.plugin-sync-all');
  if (syncAllBtn) syncAllBtn.onclick = async e => {
   const b = e.currentTarget;
   b.disabled = true;
   b.textContent = '正在拉取历史…';
   try { const r = await api('sync-plugin', {id, all: 1}); toast(`历史同步已加入后台任务 #${r.task_id}`); await loadPlugins(); admin(); }
   catch (error) { toast(error.message); } finally { b.disabled = false; }
  };
  card.querySelector('.plugin-remove').onclick = () => {
   store.pendingPluginRemove = id;
   document.querySelector('#plugin-remove-title').textContent = `移除「${pl ? pl.name : id}」？`;
   const meta = document.querySelector('#plugin-remove-meta');
   meta.textContent = pl && pl.post_count > 0 ? `该插件已同步 ${pl.post_count} 条动态。` : '该插件没有已同步的动态，直接移除即可。';
   const purgeChoice = document.querySelector('#plugin-remove-dialog .remove-choice-danger');
   if (pl && pl.post_count > 0) { purgeChoice.classList.remove('hidden'); if (purgeChoice.querySelector('input').checked === false) document.querySelector('#plugin-remove-dialog input[value="keep"]').checked = true; }
   else { purgeChoice.classList.add('hidden'); document.querySelector('#plugin-remove-dialog input[value="keep"]').checked = true; }
   document.querySelector('#plugin-remove-dialog').showModal();
  };
 });
 // 插件页工具条：筛选、全部同步与任务实时状态
 const pluginSearch = document.querySelector('#plugin-search');
 if (pluginSearch) {
  pluginSearch.oninput = () => {
   store.pluginFilter = pluginSearch.value;
   clearTimeout(pluginSearch.timer);
   pluginSearch.timer = setTimeout(() => { const pos = pluginSearch.value.length; admin(); const again = document.querySelector('#plugin-search'); if (again) { again.focus(); again.setSelectionRange(pos, pos); } }, 200);
  };
  if (store.pluginFilter) pluginSearch.value = store.pluginFilter;
 }
 const syncEvery = document.querySelector('#plugin-sync-every');
 if (syncEvery) syncEvery.onclick = async () => {
  syncEvery.disabled = true;
  let queued = 0;
  for (const pl of (store.pluginsAdmin || []).filter(x => x.enabled && !x.removed && (!x.methods || x.methods.includes('sync')))) {
   try { await api('sync-plugin', {id: pl.id}); queued++; } catch {}
  }
  if (queued) { toast(`已排队 ${queued} 个插件的同步任务`); watchPluginTasks(); }
  else { toast('没有需要同步的启用插件'); syncEvery.disabled = false; }
 };
 watchPluginTasks();
 const status = document.querySelector('#plugin-install-status') || document.querySelector('#plugin-install-dialog [data-install-status]');
 if (status && store.pluginInstallDone && Date.now() - store.pluginInstallDone < 60000 && !status.textContent) status.textContent = '编译完成，插件已就绪';
 const settingsForm = document.querySelector('#plugin-settings-form');
 if (settingsForm) settingsForm.onsubmit = async e => {
  e.preventDefault();
  const values = {};
  settingsForm.querySelectorAll('input[name],select[name]').forEach(el => { values[el.name] = el.value; });
  try {
   await api('save-plugin', {id: settingsForm.dataset.plugin, values});
   document.querySelector('#plugin-settings-dialog').close();
   await loadPlugins();
   admin();
   toast('插件设置已保存');
  } catch (error) { toast(error.message); }
 };
}

// 插件页任务实时状态：订阅任务流，直接修补卡片与工具条，不整页重渲染
let pluginEvents = null;
let hadActiveJobs = false;
export function watchPluginTasks() {
 const update = data => {
  const jobs = (data.jobs || []).filter(job => ['plugin_sync','plugin_install'].includes(job.kind));
  const busyByPlugin = {};
  let installJob = null;
  for (const job of jobs) {
   const active = ['queued','running'].includes(job.state);
   if (job.kind === 'plugin_sync' && active && job.resource?.startsWith('plugin:')) {
    busyByPlugin[job.resource.slice(7)] = `${job.state === 'queued' ? '排队中' : '同步中'}${job.phase ? ' · ' + job.phase : ''}`;
   }
   if (job.kind === 'plugin_install' && active) installJob = job;
  }
  document.querySelectorAll('.plugin-card').forEach(card => {
   const busy = busyByPlugin[card.dataset.plugin];
   card.classList.toggle('plugin-busy', !!busy);
   const label = card.querySelector('.plugin-task-state');
   if (label) label.textContent = busy || '';
   card.querySelectorAll('.plugin-sync,.plugin-sync-all,.plugin-rebuild').forEach(button => { button.disabled = !!busy; });
  });
  const installStatus = document.querySelector('#plugin-install-status') || document.querySelector('#plugin-install-dialog [data-install-status]');
  if (installStatus) {
   if (installJob) {
    installStatus.textContent = `编译任务 #${installJob.id}：${installJob.phase || (installJob.state === 'queued' ? '排队中' : '执行中')}…`;
    installStatus.dataset.task = installJob.id;
   } else {
    const previous = installStatus.dataset.task;
    if (previous) {
     const finished = (data.jobs || []).find(job => job.id === Number(previous));
     if (finished && finished.state === 'succeeded') {
      installStatus.dataset.task = '';
      installStatus.textContent = '编译完成，正在刷新插件列表…';
      store.pluginInstallDone = Date.now();
      loadPlugins().then(() => {
       if (store.page !== 'admin' || store.adminTab !== 'plugins') return;
       admin();
       const dialogStatus = document.querySelector('#plugin-install-dialog [data-install-status]');
       if (dialogStatus) dialogStatus.textContent = '编译完成，插件已就绪';
       toast('插件已就绪');
      });
     } else if (finished && ['failed','cancelled','interrupted'].includes(finished.state)) {
      installStatus.textContent = finished.error ? `编译未完成：${finished.error}` : '编译未完成';
      installStatus.dataset.task = '';
     }
    }
   }
  }
  const syncEvery = document.querySelector('#plugin-sync-every');
  if (syncEvery && Object.keys(busyByPlugin).length) syncEvery.disabled = true;
  // 活跃任务清零后自动刷新列表（同步计数/上次时间/错误态随之更新）
  const activeCount = Object.keys(busyByPlugin).length + (installJob ? 1 : 0);
  if (hadActiveJobs && activeCount === 0 && store.page === 'admin' && store.adminTab === 'plugins') {
   hadActiveJobs = false;
   loadPlugins().then(() => { if (store.page === 'admin' && store.adminTab === 'plugins') admin(); });
  } else if (activeCount > 0) {
   hadActiveJobs = true;
  }
 };
 if (pluginEvents) { update(awaitOnce(pluginEvents)); return; }
 pluginEvents = new EventSource('/api/tasks/events');
 pluginEvents.addEventListener('tasks', event => update(JSON.parse(event.data)));
 pluginEvents.onerror = () => {};
 onViewLeave(() => { pluginEvents?.close(); pluginEvents = null; });
}
function awaitOnce(events) {
 return new Promise(resolve => {
  const handler = event => { events.removeEventListener('tasks', handler); resolve(JSON.parse(event.data)); };
  events.addEventListener('tasks', handler);
 });
}
