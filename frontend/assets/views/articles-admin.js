import { store } from '../lib/store.js';
import { toast, icon, esc, dateLabel, empty } from '../lib/ui.js';
import { moreArticles, adminArticleRows, articleText } from './articles.js';
import { admin } from './admin.js';
import { trashButtonsHTML } from './trash.js';

export function articlesAdminHTML() {
 const drafts = store.articlesDrafts;
 const words = store.articlesLoaded ? store.articles.reduce((n, a) => n + (a.text_length ?? articleText(a).length), 0) : 0;
 const head = `<div class="section-heading"><h2>全部文章</h2><span>${store.articlesLoaded ? store.articlesTotal + ' 篇' + (drafts.length ? ' · ' + store.draftsTotal + ' 草稿' : '') : '…'}</span><button class="text-link" id="new-article" type="button">写新文章 ${icon('plus')}</button></div>`;
 const side = `<aside class="admin-side"><section class="side-card admin-side-card"><div class="section-heading"><h3>写作数据</h3></div><div class="stat-list"><div class="stat-row"><span>已发布</span><strong>${store.articlesLoaded ? store.articlesTotal : '—'}</strong></div>${drafts.length ? `<div class="stat-row"><span>草稿</span><strong>${store.draftsTotal}</strong></div>` : ''}<div class="stat-row"><span>已加载字数</span><strong>${store.articlesLoaded ? (words / 1000).toFixed(1) + 'k' : '—'}</strong></div></div></section>${drafts.length ? `<section class="side-card admin-side-card"><div class="section-heading"><h3>草稿箱</h3><span>${store.draftsTotal}</span></div><div class="admin-draft-list">${drafts.map(a => `<button type="button" class="admin-draft-item" data-edit-article="${a.id}"><strong>${esc(a.title)}</strong><span>${esc(dateLabel(a.created_at))}</span></button>`).join('')}</div></section>` : ''}<section class="side-card admin-side-card"><div class="section-heading"><h3>快捷操作</h3></div><div class="admin-side-actions"><button class="primary" type="button" data-new-article>写新文章</button><button class="secondary" type="button" data-admin-tab-jump="publish">静态发布</button></div></section><section class="side-card admin-side-card"><div class="section-heading"><h3>更多</h3></div><div class="admin-side-actions">{trashButtonsHTML()}</div></section></aside>`;
 return `<div class="admin-cols"><div class="panel posts-panel">${head}${store.articlesLoaded ? adminArticleRows() : empty('正在载入文章…', '', 'edit')}</div>${side}</div>`;
}

export function bindArticlesAdmin() {
 const panel = document.querySelector('.posts-panel');
 for (const [draft, next, label] of [[false, store.articlesNext, '文章'], [true, store.draftsNext, '草稿']]) {
  if (!next) continue;
  const button = document.createElement('button');
  button.type = 'button'; button.className = 'secondary'; button.textContent = '加载更多' + label;
  button.dataset.moreArticles = draft ? 'draft' : 'published';
  panel.append(button);
  button.onclick = async () => {
   button.disabled = true;
   try { await moreArticles(draft); if (panel.isConnected) admin(); }
   catch (e) { toast(e.message); button.disabled = false; }
  };
 }
}
