import { store } from '../lib/store.js';
import { morePosts } from '../lib/api.js';
import { toast, empty, postsByDate, postHTML } from '../lib/ui.js';
import { admin } from './admin.js';
import { trashButtonsHTML } from './trash.js';

export function postsAdminHTML() {
 const withImages = store.posts.filter(p => (p.images || []).length).length;
 const weekAgo = Date.now() - 7 * 86400000;
 const recentWeek = store.posts.filter(p => new Date(p.created_at).getTime() >= weekAgo).length;
 return `<div class="admin-cols"><div class="panel posts-panel"><div class="section-heading"><h2>已加载动态</h2><span>${store.posts.length} 条</span></div>${store.posts.length ? postsByDate().map(postHTML).join('') : empty('还没有动态', '在概览页的发布框写下第一条。')}</div><aside class="admin-side"><section class="side-card admin-side-card"><div class="section-heading"><h3>动态数据</h3></div><div class="stat-list"><div class="stat-row"><span>总动态</span><strong>${store.posts.length}</strong></div><div class="stat-row"><span>含图片</span><strong>${withImages}</strong></div><div class="stat-row"><span>近 7 天新增</span><strong>${recentWeek}</strong></div></div></section><section class="side-card admin-side-card"><div class="section-heading"><h3>快捷操作</h3></div><div class="admin-side-actions"><button class="secondary" type="button" data-admin-tab-jump="overview">去发布动态</button><button class="secondary" type="button" data-admin-tab-jump="publish">静态发布</button></div></section><section class="side-card admin-side-card"><div class="section-heading"><h3>更多</h3></div><div class="admin-side-actions">{trashButtonsHTML()}</div></section></aside></div>`;
}

export function bindPostsAdmin() {
 if (store.postsNext) {
  const panel = document.querySelector('.posts-panel');
  panel.insertAdjacentHTML('beforeend', '<button type="button" class="secondary" id="admin-more-posts">加载更多动态</button>');
  document.querySelector('#admin-more-posts').onclick = async e => {
   e.target.disabled = true;
   try { await morePosts(); if (panel.isConnected) admin(); } catch (error) { toast(error.message); e.target.disabled = false; }
  };
 }
}
