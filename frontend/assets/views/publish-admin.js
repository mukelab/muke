import { store } from '../lib/store.js';
import { api, apiGet } from '../lib/api.js';
import { icon, esc, toast } from '../lib/ui.js';
import { onViewLeave } from '../lib/lifecycle.js';
import { admin } from './admin.js';

export function publishHTML() {
 return `<div class="settings-cols"><div class="settings-left"><div class="panel export-panel"><span class="eyebrow">STATIC EXPORT</span><h2>生成静态站点</h2><p>导出纯静态 HTML，包含已加载动态、文章及插件内容；已审评论烘焙为只读。</p><div class="panel-actions"><button id="export-site" class="primary">${icon('download')}生成静态站点</button><button id="download-static" class="secondary" type="button">下载站点包 (zip)</button></div><p id="export-status" class="export-status" role="status">导出目录：项目内的 dist/；下载打包最近一次生成结果</p></div></div><div><div class="panel netlify-panel"><span class="eyebrow">ONE CLICK TO NETLIFY</span><h2>一键部署</h2>${store.state.netlify?.has_token ? `<p class="small-label">已绑定站点 ${esc(store.state.netlify?.site || '')}</p>` : '<p class="small-label">先保存访问令牌和站点 ID，之后点一下即可自动导出并上传。</p>'}<div class="panel-actions"><button id="deploy-site" class="primary">部署到 Netlify ${icon('arrow')}</button><button id="cancel-deploy" class="secondary" type="button" hidden>取消部署</button></div><div class="panel-links">${store.state.capabilities?.comment_sync ? '<button id="sync-comments" class="text-link" type="button" title="更新第三方评论与点赞计数，下次部署时使用">同步评论</button>' : ''}<button id="netlify-toggle" class="text-link" type="button" aria-expanded="false">${store.state.netlify?.has_token ? '修改配置' : '配置凭据'}</button></div><form id="auto-deploy-form"><label class="auto-deploy-check"><input type="checkbox" name="auto_deploy" ${store.state.netlify?.auto_deploy ? 'checked' : ''}>发布新动态后自动部署（默认关闭）</label><label>防抖等待（分钟）<input name="auto_deploy_debounce" type="number" min="1" max="1440" value="${store.state.netlify?.auto_deploy_debounce ?? 10}"></label><p class="small-label">静默指定分钟无新动态才执行，期间再发动态会顺延计时；手动发布与插件同步产生的新动态触发。</p><button class="secondary" type="submit">保存自动部署设置</button></form><div id="netlify-form-wrap" ${store.state.netlify?.has_token ? 'hidden' : ''}><form id="netlify-form"><label>访问令牌<input name="token" type="password" autocomplete="off" placeholder="${store.state.netlify?.has_token ? '已保存，留空则保持不变' : 'Netlify Access Token'}"></label><label>站点 ID<input name="site" value="${esc(store.state.netlify?.site || '')}" placeholder="例如 my-site-1234 或站点 UUID"></label><button class="secondary" type="submit">保存设置</button></form></div><p id="netlify-status" class="export-status" role="status">${store.state.netlify?.has_token ? '点击上方按钮：后台任务自动导出并上传，可离开页面。' : ''}</p><div id="deploy-progress" class="deploy-bar" hidden><i></i></div>${store.state.capabilities?.comment_sync ? '<p id="comment-sync-status" class="small-label" role="status">评论计数单独同步，部署时使用已保存的结果。</p>' : ''}</div></div></div>`;
}

// 一键部署轮询：后台任务独立于页面运行，进入发布页签或点部署后开始，切走切回自动恢复显示
let deployTimer = null, deployToast = false, deployStarting = false;
export function stopDeployPoll() { if (deployTimer) { clearInterval(deployTimer); deployTimer = null; } deployToast = false; deployStarting = false; }
function deployPhaseText(st) {
 if (st.state === 'exporting') return '正在导出静态站点…（可离开本页）';
 if (st.state === 'uploading') return `正在上传文件 ${st.files_done}/${st.files_total}${st.current ? '（' + esc(st.current.split('/').pop()) + '）' : ''}，可离开本页`;
 if (st.state === 'waiting') return st.files_total > 0 ? `已上传 ${st.files_total} 个文件，等待 Netlify 构建生效…` : '内容无变化，等待 Netlify 构建生效…';
 return '';
}
export function pollDeploy(started) {
 if (started) { deployToast = true; deployStarting = true; }
 if (deployTimer) return;
 const tick = async () => {
  let d = null;
  try { d = await apiGet('deploy-status'); } catch { return; }
  const s2 = document.querySelector('#netlify-status');
  if (!s2) return; // 不在发布页签：轮询保持，切回来自动恢复渲染
  const st = d?.status, pd = d?.pending;
  const cancel = document.querySelector('#cancel-deploy');
  if (cancel) { cancel.hidden = !['exporting', 'uploading', 'waiting'].includes(st?.state); cancel.disabled = !!d?.cancelling; cancel.textContent = d?.cancelling ? '正在取消…' : '取消部署'; }
  const bar = document.querySelector('#deploy-progress'), btn = document.querySelector('#deploy-site');
  if (!st || !['exporting','uploading','waiting'].includes(st.state)) {
   if (deployStarting) return; // 启动请求在途：旧终态（上次 done/error）不渲染、不停轮询，等新占位落盘再显示
   if (bar) bar.hidden = true;
   if (btn) btn.disabled = false;
   let html;
   if (st?.state === 'done') { html = `部署完成：<a href="${esc(st.url)}" target="_blank" rel="noopener">${esc(st.url)}</a>`; if (deployToast) toast('已部署到 Netlify'); }
   else if (st?.state === 'cancelled') html = '部署已取消' + (st.error ? '：' + esc(st.error) : '');
   else if (st?.state === 'error') html = '部署失败：' + esc(st.error || '未知错误');
   else html = esc(store.state.netlify?.has_token ? '点击上方按钮：后台任务自动导出并上传，可离开页面。' : '先保存访问令牌和站点 ID，之后点一下即可自动导出并上传。');
   if (pd) html += ` · 自动部署约 ${Math.max(1, Math.ceil(pd.in / 60))} 分钟后执行（新动态顺延）`;
   s2.innerHTML = html;
   deployToast = false; deployStarting = false;
   if (!pd) { clearInterval(deployTimer); deployTimer = null; } // 无排队任务才停轮询；有则继续刷倒计时
   return;
  }
  if (btn) btn.disabled = true;
  if (bar) {
   const pct = st.files_total > 0 ? Math.round(100 * st.files_done / st.files_total) : 0;
   bar.hidden = st.state !== 'uploading' || st.files_total === 0;
   bar.firstElementChild.style.width = pct + '%';
  }
  s2.textContent = deployPhaseText(st);
 };
 tick();
 deployTimer = setInterval(tick, 2000);
}

export function bindPublishAdmin() {
 const exportBtn = document.querySelector('#export-site');
 if (exportBtn) exportBtn.onclick = async e => {const b=e.currentTarget;b.disabled=true;const s=document.querySelector('#export-status');s.textContent='已加入后台任务，正在生成静态站点…（可离开本页，进度见任务页）';try{const {task_id}=await api('export',{});for(;;){await new Promise(r=>setTimeout(r,1000));const jobs=await apiGet('tasks');const job=(jobs.jobs||[]).find(j=>j.id===task_id);if(!job)throw new Error('任务记录丢失');if(job.state==='running'&&job.phase)s.textContent=`${job.phase}…（可离开本页）`;if(!['queued','running'].includes(job.state)){if(job.state==='succeeded'){const extra=Object.entries(job.result?.plugins||{}).map(([id,n])=>`${n} 个 ${id}`).join('、');s.textContent=`已导出 ${job.result.posts} 条动态${extra?'、'+extra:''}。`;toast('静态站点已生成');}else s.textContent=job.error||'导出未完成';break;}}}catch(error){s.textContent=error.message;}finally{b.disabled=false;}};
 const netlifyForm = document.querySelector('#netlify-form');
 if (netlifyForm) netlifyForm.onsubmit = async e => {e.preventDefault();try{await api('netlify-save',Object.fromEntries(new FormData(e.target)));store.state=await api('state');toast('Netlify 设置已保存');admin();}catch(error){toast(error.message);}};
 const autoDeployForm = document.querySelector('#auto-deploy-form');
 if (autoDeployForm) autoDeployForm.onsubmit = async e => {e.preventDefault();const d=Object.fromEntries(new FormData(e.target));d.auto_deploy=d.auto_deploy?'1':'0';try{await api('save-settings',d);store.state=await api('state');toast('自动部署设置已保存');admin();}catch(error){toast(error.message);}};
 const syncComments = document.querySelector('#sync-comments');
 if (syncComments) {
  const status = document.querySelector('#comment-sync-status');
  let starting = false, taskId = null, latestJobs = [];
  const events = new EventSource('/api/tasks/events');
  const renderSync = () => {
   if (starting) return;
   const job = latestJobs.find(job => taskId ? job.id === taskId : job.kind === 'comment_sync');
   if (!job) return;
   const active = ['queued', 'running'].includes(job.state);
   syncComments.disabled = active;
   status.textContent = active ? `评论同步 #${job.id}：${job.state === 'queued' ? '排队中' : (job.phase || '同步中')}…` : job.state === 'succeeded' ? `已更新 ${job.result.synced} 条内容的评论计数，下次部署时生效。` : `评论同步${job.state === 'cancelled' ? '已取消' : '失败'}：${job.error || '请在任务页查看详情'}`;
   if (!active) taskId = null;
  };
  events.addEventListener('tasks', event => { latestJobs = JSON.parse(event.data).jobs; renderSync(); });
  syncComments.onclick = async () => {
   starting = true; syncComments.disabled = true; status.textContent = '正在提交评论同步任务…';
   try { const result = await api('sync-comments', {}); taskId = result.task_id; status.textContent = `评论同步任务 #${taskId} 已排队，可在任务页查看进度。`; starting = false; renderSync(); }
   catch (error) { status.textContent = error.message; syncComments.disabled = false; }
   finally { starting = false; }
  };
  onViewLeave(() => events.close());
 }
 const dlBtn = document.querySelector('#download-static');
 const netlifyToggle = document.querySelector('#netlify-toggle');
 if (netlifyToggle) netlifyToggle.onclick = () => {
  const wrap = document.querySelector('#netlify-form-wrap');
  wrap.hidden = !wrap.hidden;
  netlifyToggle.setAttribute('aria-expanded', String(!wrap.hidden));
 };
 if (dlBtn) dlBtn.onclick = () => { window.location = '/api?action=download-static'; };
 const cancelDeploy = document.querySelector('#cancel-deploy');
 if (cancelDeploy) cancelDeploy.onclick = async () => {
  cancelDeploy.disabled = true;
  try { await api('cancel-deploy', {}); cancelDeploy.textContent = '正在取消…'; pollDeploy(false); }
  catch (error) { toast(error.message); cancelDeploy.disabled = false; }
 };
 const deployBtn = document.querySelector('#deploy-site');
 if (deployBtn) deployBtn.onclick = async e => {const b=e.currentTarget;b.disabled=true;const s2=document.querySelector('#netlify-status');s2.textContent='正在启动后台部署任务…';pollDeploy(true);try{await api('netlify-deploy',{});deployStarting=false;}catch(error){stopDeployPoll();s2.textContent=error.message;b.disabled=false;}};
 if (deployBtn) pollDeploy();
}
