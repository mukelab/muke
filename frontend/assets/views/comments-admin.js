import { store } from '../lib/store.js';
import { api, apiGet } from '../lib/api.js';
import { icon, esc, dateLabel, empty } from '../lib/ui.js';
import { admin } from './admin.js';

export async function loadCommentsAdmin(status = 'all') {
 try { const d = await apiGet('comments-admin', {status}); store.commentsData = d; }
 catch { store.commentsData = {comments: [], counts: {all: 0, approved: 0, pending: 0, spam: 0}}; }
}

export function commentsHTML() {
 const d = store.commentsData;
 const opts = store.state.options || {};
 const provider = opts.comment_provider || '';
 const thirdParty = ['waline', 'twikoo', 'custom'].includes(provider);
 const embedHints = { waline: 'serverURL，如 https://waline.example.com', twikoo: 'envId 或部署地址', custom: 'iframe 页面地址' };
 const field = (name, label, input) => `<label>${label}${input}</label>`;
 const sel = (name, options, cur) => `<select name="${name}">${options.map(([v, l]) => `<option value="${v}" ${cur === v ? 'selected' : ''}>${l}</option>`).join('')}</select>`;
 const inp = (name, type, val, extra = '') => `<input name="${name}" type="${type}" value="${esc(String(val ?? ''))}" ${extra}>`;
 const settingsPanel = `<div class="panel comment-settings">
   <div class="section-heading"><h2>评论设置</h2></div>
   <form id="comment-provider-form">
    <div class="option-group"><h4>基础</h4><div class="options-grid">
     ${field('comment_provider', '评论系统', sel('comment_provider', [['','自带（原生）'],['off','关闭评论'],['giscus','giscus'],['waline','Waline'],['twikoo','Twikoo'],['custom','自定义 iframe']], provider))}
     ${field('comment_moderation', '审核策略', sel('comment_moderation', [['','先发后审（默认）'],['pre','先审后发']], opts.comment_moderation || ''))}
     ${field('comment_scope', '评论范围', sel('comment_scope', [['','文章 + 动态'],['article','仅文章']], opts.comment_scope || ''))}
     ${field('comment_rate_seconds', '频控窗口（秒）', inp('comment_rate_seconds', 'number', opts.comment_rate_seconds ?? 60, 'min="0" max="3600"'))}
    </div></div>
    <div class="option-group giscus-group${provider === 'giscus' ? '' : ' hidden'}"><h4>giscus</h4><p class="small-label">在 <a href="https://giscus.app/zh-CN" target="_blank" rel="noopener">giscus 配置页</a>选择公开仓库和 Announcements 类型分类，填写生成代码中的对应值。访客通过 GitHub 登录，评论在仓库 Discussions 管理。</p><div class="options-grid">
     ${field('giscus_repo', 'GitHub 仓库（data-repo）', inp('giscus_repo', 'text', opts.giscus_repo, 'placeholder="所有者/仓库名"'))}
     ${field('giscus_repo_id', '仓库 ID（data-repo-id）', inp('giscus_repo_id', 'text', opts.giscus_repo_id, 'placeholder="R_…"'))}
     ${field('giscus_category_id', '分类 ID（data-category-id）', inp('giscus_category_id', 'text', opts.giscus_category_id, 'placeholder="DIC_…"'))}
    </div><p class="small-label">文章和动态分别关联独立讨论；原生评论的审核、频控、邮件及反垃圾设置不作用于 giscus。</p></div>
    <div class="option-group embed-group${thirdParty ? '' : ' hidden'}"><h4>第三方嵌入</h4><div class="options-grid">
     ${field('comment_embed_url', '嵌入地址', inp('comment_embed_url', 'text', opts.comment_embed_url, `placeholder="${embedHints[provider] || '见各系统文档'}"`))}
    </div></div>
    <div class="option-group"><h4>邮件通知 <span class="small-label">（可选，留空不启用）</span></h4><div class="options-grid">
     ${field('smtp_host', 'SMTP 服务器', inp('smtp_host', 'text', store.state.comment_settings?.smtp_host, 'placeholder="如 smtp.qq.com"'))}
     ${field('smtp_port', 'SMTP 端口', inp('smtp_port', 'number', store.state.comment_settings?.smtp_port ?? 465, 'min="1" max="65535"'))}
     ${field('smtp_user', 'SMTP 账号', inp('smtp_user', 'text', store.state.comment_settings?.smtp_user))}
     ${field('smtp_pass', 'SMTP 授权码', inp('smtp_pass', 'password', '', 'placeholder="留空则保持不变"'))}
     ${field('notify_email', '通知邮箱', inp('notify_email', 'text', store.state.comment_settings?.notify_email, 'placeholder="新评论通知到"'))}
    </div></div>
    <div class="option-group"><h4>反垃圾</h4><div class="options-grid">
     ${field('akismet_key', 'Akismet Key', inp('akismet_key', 'text', store.state.comment_settings?.akismet_key, 'placeholder="留空不启用"'))}
    </div></div>
    <div class="dialog-actions left"><button class="secondary" type="submit">保存评论设置</button></div>
   </form></div>`;
 const listPanel = !d ? '<div class="panel"><p class="small-label">正在载入评论…</p></div>' : (() => {
  const counts = d.counts || {all: 0, approved: 0, pending: 0, spam: 0};
  const filters = [['all', `全部 ${counts.all}`], ['approved', `已发 ${counts.approved}`], ['pending', `待审 ${counts.pending}`], ['spam', `垃圾 ${counts.spam}`]];
  const row = c => `<div class="comment-admin-row" data-cid="${c.id}"><div class="comment-admin-main"><strong>${esc(c.author)}</strong> <span class="small-label">评论 ${c.kind === 'article' ? '文章' : '动态'}「${esc(c.target_label)}」· ${esc(dateLabel(c.created_at))}</span>${c.status !== 'approved' ? `<em class="draft-badge">${c.status === 'pending' ? '待审' : '垃圾'}</em>` : ''}<p>${esc(c.content)}</p></div><div class="post-admin"><button class="icon-button" data-comment-spam="${c.id}" aria-label="标垃圾" title="标垃圾">${icon('trash')}</button>${c.status !== 'approved' ? `<button class="icon-button" data-comment-approve="${c.id}" aria-label="恢复显示" title="恢复显示">${icon('check')}</button>` : ''}<button class="icon-button" data-comment-delete="${c.id}" aria-label="彻底删除" title="彻底删除">${icon('close')}</button></div></div>`;
  return `<div class="panel comment-admin-panel"><div class="section-heading"><h2>评论管理</h2><span class="small-label">先发后审：标过垃圾的 IP 后续评论自动进待审</span></div><div class="comment-filters">${filters.map(([k, l]) => `<button data-comment-filter="${k}" class="${(store.commentsFilter || 'all') === k ? 'active' : ''}">${l}</button>`).join('')}</div><div class="comment-admin-list">${d.comments.length ? d.comments.map(row).join('') : empty('还没有评论', '访客评论会显示在这里。', 'chat')}</div></div>`;
 })();
 return `<div class="sub-tabs" role="group" aria-label="评论管理与设置">${[['list', '评论管理'], ['settings', '评论设置']].map(([key, label]) => `<button type="button" class="tab${store.commentsTab === key ? ' selected' : ''}" data-comments-tab="${key}" aria-pressed="${store.commentsTab === key}">${label}</button>`).join('')}</div><div data-comments-panel="list" ${store.commentsTab === 'list' ? '' : 'hidden'}>${listPanel}</div><div data-comments-panel="settings" ${store.commentsTab === 'settings' ? '' : 'hidden'}>${settingsPanel}</div>`;
}

export function bindCommentsAdmin() {
 if (!store.commentsData) {
  loadCommentsAdmin().then(() => admin()).catch(() => admin());
  return;
 }
 document.querySelectorAll('[data-comments-tab]').forEach(button => button.onclick = () => {
  store.commentsTab = button.dataset.commentsTab;
  document.querySelectorAll('[data-comments-tab]').forEach(tab => {
   const selected = tab.dataset.commentsTab === store.commentsTab;
   tab.classList.toggle('selected', selected);
   tab.setAttribute('aria-pressed', String(selected));
  });
  document.querySelectorAll('[data-comments-panel]').forEach(panel => { panel.hidden = panel.dataset.commentsPanel !== store.commentsTab; });
 });
 document.querySelectorAll('[data-comment-filter]').forEach(b => b.onclick = () => { store.commentsFilter = b.dataset.commentFilter; loadCommentsAdmin(store.commentsFilter).then(() => admin()); });
 document.querySelectorAll('[data-comment-spam],[data-comment-approve],[data-comment-delete]').forEach(b => b.onclick = async () => {
  const op = b.dataset.commentSpam ? 'spam' : b.dataset.commentApprove ? 'approve' : 'delete';
  const id = b.dataset.commentSpam || b.dataset.commentApprove || b.dataset.commentDelete;
  try { await api('moderate-comment', {id: Number(id), op}); await loadCommentsAdmin(store.commentsFilter || 'all'); admin(); toast(op === 'delete' ? '已删除' : op === 'spam' ? '已标垃圾' : '已恢复'); } catch (e) { toast(e.message); }
 });
 const commentForm = document.querySelector('#comment-provider-form');
 if (commentForm) commentForm.onsubmit = async e => {e.preventDefault();try{await api('save-settings',Object.fromEntries(new FormData(e.target)));store.state=await api('state');toast('评论设置已保存');admin();}catch(error){toast(error.message);}};
 const providerSelect = document.querySelector('#comment-provider-form select[name=comment_provider]');
 if (providerSelect) providerSelect.onchange = () => {
  const v = providerSelect.value;
  const hints = { waline: 'serverURL，如 https://waline.example.com', twikoo: 'envId 或部署地址', custom: 'iframe 页面地址' };
  const group = document.querySelector('.embed-group');
  const embedInput = document.querySelector('#comment-provider-form input[name=comment_embed_url]');
  if (group) group.classList.toggle('hidden', !['waline', 'twikoo', 'custom'].includes(v));
  document.querySelector('.giscus-group')?.classList.toggle('hidden', v !== 'giscus');
  if (embedInput) embedInput.placeholder = hints[v] || '';
 };
}
