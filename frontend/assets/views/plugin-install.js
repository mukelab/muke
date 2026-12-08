import { api, apiGet } from '../lib/api.js';
import { toast, esc } from '../lib/ui.js';
import { store } from '../lib/store.js';
import { onViewLeave } from '../lib/lifecycle.js';

export function pluginInstallHTML() {
 return '';
}

const formFields = kind => kind === 'local'
 ? `<label>仓库路径（服务机器）<input name="source" type="text" required placeholder="/home/用户名/my-plugin"></label><p class="small-label">填写 MUKE 服务机器上的 Git 仓库绝对路径，允许包含未提交修改。</p>`
 : `<label>仓库地址<input name="source" type="text" required placeholder="https://github.com/作者/插件仓库"></label><p class="small-label">公开 GitHub 仓库，默认分支；安装会在服务机器上编译并执行仓库代码，请使用你信任的来源。</p>`;

export function bindPluginInstall(onQueued) {
 const dialog = document.querySelector('#plugin-install-dialog');
 if (!dialog) return;
 const controller = new AbortController();
 let events = null;
 onViewLeave(() => { controller.abort(); events?.close(); });

 // 两个手动安装表单（GitHub / 本地共用逻辑）
 const forms = [...dialog.querySelectorAll('form[data-kind]')];
 forms.forEach(form => {
  const kind = form.dataset.kind;
  form.innerHTML = `<div class="options-grid" style="grid-template-columns:1fr"><label>来源<span class="small-label">${kind === 'local' ? '本地 Git 仓库' : 'GitHub'}</span></label>${formFields(kind)}</div><button class="secondary" type="button" data-scan>扫描仓库</button><p class="small-label" data-scan-status role="status"></p><label>插件子目录<select name="path"><option value="">仓库根目录</option></select></label><p class="small-label" data-install-status role="status"></p><button class="primary" type="submit" disabled>安装</button>`;
  let scanned = '';
  const identity = () => form.elements.source.value.trim();
  form.querySelector('[data-scan]').onclick = async event => {
   if (!form.reportValidity()) return;
   const button = event.target, status = form.querySelector('[data-scan-status]'), requested = identity();
   button.disabled = true; status.textContent = '正在获取仓库…';
   try {
    const result = await api('discover-plugins', {source_kind: kind, source: requested});
    const render = data => {
     const job = data.jobs.find(job => job.id === result.task_id);
     if (!job || controller.signal.aborted) return;
     status.textContent = `任务 #${job.id}：${job.phase || job.state}`;
     if (['queued','running'].includes(job.state)) return;
     events?.close(); button.disabled = false;
     if (requested !== identity()) { status.textContent = '来源已改变，请重新扫描。'; return; }
     if (job.state !== 'succeeded') { status.textContent = job.error || '扫描已取消'; return; }
     scanned = requested;
     form.elements.path.innerHTML = job.result.plugins.map(p => `<option value="${esc(p.path)}">${esc(p.name)} ${esc(p.version)} · ${esc(p.path || '根目录')}</option>`).join('');
     form.querySelector('[type=submit]').disabled = false;
     status.textContent = `找到 ${job.result.plugins.length} 个插件，确认后安装。`;
    };
    events?.close(); events = new EventSource('/api/tasks/events');
    events.addEventListener('tasks', e => render(JSON.parse(e.data)));
    render(await apiGet('tasks', {}, {signal: controller.signal}));
   } catch (error) { if (!controller.signal.aborted) status.textContent = error.message; button.disabled = false; }
  };
  form.onsubmit = async event => {
   event.preventDefault();
   const button = form.querySelector('[type=submit]'); button.disabled = true;
   try {
    const result = await api('install-plugin', {source_kind: kind, source: identity(), path: scanned === identity() ? form.elements.path.value : ''});
    const status = form.querySelector('[data-install-status]');
    status.textContent = `安装任务 #${result.task_id} 已排队…`;
    toast(`已加入安装任务 #${result.task_id}，完成后自动刷新列表`);
    dialog.close();
    onQueued();
   } catch (error) { toast(error.message); button.disabled = false; }
  };
 });

 // Tab 切换
 dialog.querySelectorAll('.install-tab').forEach(tab => tab.onclick = () => {
  dialog.querySelectorAll('.install-tab').forEach(t => { t.classList.toggle('selected', t === tab); t.setAttribute('aria-selected', t === tab); });
  dialog.querySelectorAll('.install-panel').forEach(p => p.hidden = p.dataset.installPanel !== tab.dataset.installTab);
 });

 // 插件市场：索引条目 + 已安装状态 + 一键安装
 const market = dialog.querySelector('#plugin-index-list');
 const loadIndex = async () => {
  market.innerHTML = '<p class="small-label">正在读取索引…</p>';
  try {
   const index = await apiGet('plugin-index', {}, {signal: controller.signal});
   const installed = new Set((store.pluginsAdmin || []).map(pl => pl.id));
   const entries = index.plugins || [];
   if (!entries.length) { market.innerHTML = '<p class="small-label">索引为空，可从 GitHub 或本地仓库手动安装。</p>'; return; }
   market.innerHTML = entries.map(entry => {
    const has = installed.has(entry.id);
    return `<div class="market-item"><span class="avatar market-icon">${esc((entry.name || '?').slice(0, 1))}</span><div class="market-info"><strong>${esc(entry.name)}</strong><p class="small-label">${esc(entry.description || '')}</p></div>${has ? '<span class="market-badge">已安装</span>' : `<button class="secondary" type="button" data-market-install='${esc(JSON.stringify({repo: entry.repo, path: entry.path || ''}))}'>安装</button>`}</div>`;
   }).join('');
   market.querySelectorAll('[data-market-install]').forEach(button => button.onclick = async () => {
    const chosen = JSON.parse(button.dataset.marketInstall);
    button.disabled = true; button.textContent = '安装中…';
    try {
     const result = await api('install-plugin', {source_kind: 'github', source: chosen.repo, path: chosen.path});
     toast(`已加入安装任务 #${result.task_id}，完成后自动刷新列表`);
     dialog.close();
     onQueued();
    } catch (error) { toast(error.message); button.disabled = false; button.textContent = '安装'; }
   });
  } catch (error) { if (!controller.signal.aborted) market.innerHTML = `<p class="small-label">${esc(error.message)}</p>`; }
 };
 dialog.addEventListener('close', () => { events?.close(); });
 return { open: () => { loadIndex(); dialog.showModal(); } };
}
