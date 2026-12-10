import { store } from '../lib/store.js';
import { api } from '../lib/api.js';
import { beginView, onViewLeave } from '../lib/lifecycle.js';
import { pushHistory } from '../lib/navigation.js';
import { icon, esc, toast, empty, profileName, updateProfile, postHTML, postsByDate } from '../lib/ui.js';
import { composer, bindComposer } from '../components/composer.js';
import { loadArticles, adminArticleRows } from './articles.js';
import { renderArticleEditor } from './editor.js';
import { tasksHTML, bindTasks } from './tasks.js';
import { modelsHTML, bindModels } from './models.js';
import { postsAdminHTML, bindPostsAdmin } from './posts-admin.js';
import { articlesAdminHTML, bindArticlesAdmin } from './articles-admin.js';
import { commentsHTML, bindCommentsAdmin } from './comments-admin.js';
import { publishHTML, bindPublishAdmin, stopDeployPoll } from './publish-admin.js';
import { optionsFormHTML, bindOptionsAdmin } from './options-admin.js';
import { settingsHTML, bindSettingsAdmin } from './settings-admin.js';
import { pluginsAdminHTML, bindPluginsAdmin, pluginCardHTML } from './plugins-admin.js';
import { bindTrash } from './trash.js';

export function adminSectionHTML() {
 if (store.adminTab === 'models') return modelsHTML();
 if (store.adminTab === 'tasks') return tasksHTML();
 if (store.adminTab === 'posts') return postsAdminHTML();
 if (store.adminTab === 'articles') return articlesAdminHTML();
 if (store.adminTab === 'comments') return commentsHTML();
 if (store.adminTab === 'publish') return publishHTML();
 if (store.adminTab === 'options') return optionsFormHTML();
 if (store.adminTab === 'plugins') return pluginsAdminHTML();
 if (store.adminTab === 'settings') return settingsHTML();
 const recentPosts = postsByDate().slice(0, 5);
 const recentArticles = [...store.articlesDrafts, ...store.articles].slice(0, 5);
 return `<div class="admin-hero"><span class="eyebrow">ADMIN CONSOLE · v${esc(store.state.version)}</span><h1>你好，${profileName()}<span>。</span></h1><p>动态、文章、评论与站点发布，都在这里管理。</p><div class="stat-grid"><div><span>已发布动态</span><strong>${store.postsTotal}<small>条记录</small></strong>${icon('edit')}</div><div><span>文章随笔</span><strong>${store.articlesLoaded ? store.articlesTotal : '—'}<small>篇${store.articlesDrafts.length ? ' · ' + store.draftsTotal + ' 草稿' : ''}</small></strong>${icon('edit')}</div><div><span>站点状态</span><strong class="status-text"><span class="online-dot"></span>运行中</strong><small>数据保存在本地</small></div></div></div>
 <div class="panel create-panel"><div class="section-heading"><h2>记录此刻</h2><button class="text-link" id="go-new-article" type="button">写文章更尽兴？去编辑器 ${icon('arrow')}</button></div>${composer()}</div>
 <div class="overview-grid"><div class="panel posts-panel"><div class="section-heading"><h2>最近动态</h2><button class="text-link" data-admin-tab-jump="posts" type="button">全部 ${store.posts.length} 条 ${icon('arrow')}</button></div>${recentPosts.length ? recentPosts.map(postHTML).join('') : empty('还没有动态', '在上方发布框写下第一条。')}</div>
 <div class="panel posts-panel"><div class="section-heading"><h2>最近文章</h2><button class="text-link" data-admin-tab-jump="articles" type="button">全部管理 ${icon('arrow')}</button></div>${recentArticles.length ? adminArticleRows() : empty('还没有文章', '支持 Markdown 和富文本。', 'edit')}</div></div>`;
}

export function admin() {
 beginView();
 onViewLeave(stopDeployPoll);
 if(!store.state.admin) {
  store.main.innerHTML = `<div class="auth-wrap"><div class="auth-card"><span class="auth-symbol">m·</span><span class="eyebrow">${store.state.setup ? 'A NEW BEGINNING' : 'WELCOME BACK'}</span><h1>${store.state.setup ? '开始使用' : '欢迎回来'}</h1><p>${store.state.setup ? '创建管理员账号，开始记录与分享。' : '输入账号与密码，进入管理后台。'}</p><form id="auth-form"><label>用户名<input name="username" required minlength="2" maxlength="40" autocomplete="username" placeholder="你的管理员用户名"></label><label>密码<input name="password" type="password" required minlength="${store.state.setup ? 10 : 1}" maxlength="200" autocomplete="${store.state.setup ? 'new-password' : 'current-password'}" placeholder="${store.state.setup ? '至少 10 位密码' : '输入密码'}"></label><p id="auth-error" class="form-error" role="alert"></p><button class="primary" type="submit">${store.state.setup ? '创建并进入后台' : '登录管理后台'} ${icon('arrow')}</button></form><small>${store.state.setup ? '首次设置仅限服务器本机访问。' : '仅管理员可访问本页。'}</small></div></div>`;
  document.querySelector('#auth-form').onsubmit = async e => { e.preventDefault(); const button=e.target.querySelector('button');button.disabled=true;try { await api(store.state.setup ? 'setup' : 'login',Object.fromEntries(new FormData(e.target))); store.state=await api('state'); await loadArticles(true); updateProfile(); admin(); } catch(error) { document.querySelector('#auth-error').textContent=error.message; } finally {button.disabled=false;} }; return;
 }
 if (store.editingArticle !== false) { renderArticleEditor(); return; }
 if (!store.articlesLoaded) loadArticles().then(() => { if (store.page === 'admin' && store.editingArticle === false) admin(); }).catch(() => {});
 const tabs = [['overview', '概览'], ['posts', '动态'], ['articles', '文章'], ['plugins', '插件'], ['comments', '评论'], ['tasks', '任务'], ['models', '模型'], ['options', '参数'], ['settings', '设置'], ['publish', '发布']];
 const urlTab = new URLSearchParams(location.search).get('tab');
 if (urlTab && tabs.some(([key]) => key === urlTab)) store.adminTab = urlTab; // 刷新/直达时按 URL 恢复页签
 store.main.innerHTML = `<div class="admin-page">
 <div class="top-tabs admin-tabs">${tabs.map(([key, label]) => `<button class="tab${store.adminTab === key ? ' selected' : ''}" data-admin-tab="${key}" type="button">${label}</button>`).join('')}<span class="admin-exit"><button id="logout" class="text-link" type="button">退出登录</button></span></div>
 <div id="admin-body">${adminSectionHTML()}</div></div>`;
 document.querySelectorAll('[data-admin-tab]').forEach(button => button.onclick = () => { store.adminTab = button.dataset.adminTab; pushHistory('/admin?tab=' + store.adminTab); admin(); });
 bindAdminSection();
}

function bindAdminSection() {
 bindTrash();
 if (store.adminTab === 'models') bindModels();
 if (store.adminTab === 'tasks') bindTasks();
 if (store.adminTab === 'posts') bindPostsAdmin();
 if (store.adminTab === 'articles') bindArticlesAdmin();
 if (store.adminTab === 'comments') bindCommentsAdmin();
 if (store.adminTab === 'publish') bindPublishAdmin();
 if (store.adminTab === 'options') bindOptionsAdmin();
 if (store.adminTab === 'settings') bindSettingsAdmin();
 if (store.adminTab === 'plugins') bindPluginsAdmin();
 bindComposer();
 document.querySelector('#logout').onclick = async () => {try{await api('logout',{});store.state=await api('state'); await loadArticles(true);admin();}catch(e){toast(e.message);}};
 document.querySelectorAll('[data-admin-tab-jump]').forEach(button => button.onclick = () => { store.adminTab = button.dataset.adminTabJump; pushHistory('/admin?tab=' + store.adminTab); admin(); });
 const goNew = document.querySelector('#go-new-article');
 if (goNew) goNew.onclick = () => { store.editingArticle = 'new'; store.editorFormat = 'md'; admin(); };
 const newBtns = document.querySelectorAll('[data-new-article],#new-article');
 newBtns.forEach(b => b.onclick = () => { store.editingArticle = 'new'; store.editorFormat = 'md'; admin(); });
}
