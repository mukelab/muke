import { api } from '../lib/api.js';
import { esc, toast, empty } from '../lib/ui.js';
import { store } from '../lib/store.js';
import { admin } from './admin.js';

// 回收站：跨动态/文章两资源的删除条目列表，30 天后自动清理
const RETENTION_DAYS = 30;

function daysLeft(deletedAt) {
  const gone = new Date(deletedAt).getTime();
  const left = Math.max(0, Math.ceil((gone + RETENTION_DAYS * 86400000 - Date.now()) / 86400000));
  return left;
}

function row(kind, item) {
  const label = kind === 'post' ? '动态' : '文章';
  const left = daysLeft(item.deleted_at);
  return `<div class="item-row trash-row" data-kind="${kind}" data-id="${item.id}"><div class="item-main"><strong>${esc(item.title)}</strong><span class="small-label">${label} · ${esc(item.deleted_at.slice(0, 16).replace('T', ' '))} 删除 · 剩 ${left} 天</span></div><button class="text-link" data-trash-restore="${kind}:${item.id}">恢复</button><button class="text-link trash-purge" data-trash-purge="${kind}:${item.id}">永久删除</button></div>`;
}

export function bindTrash() {
  document.querySelectorAll('[data-open-trash]').forEach(button => button.onclick = () => openTrash());
  const dialog = document.querySelector('#trash-dialog');
  if (!dialog) return;
  const list = dialog.querySelector('#trash-list');
  const render = data => {
    const entries = [
      ...(data.posts || []).map(item => row('post', item)),
      ...(data.articles || []).map(item => row('article', item)),
    ];
    list.innerHTML = entries.length ? `<div class="item-list">${entries.join('')}</div>` : empty('回收站是空的', '删除的动态与文章会在这里保留 30 天。');
  };
  const reload = async () => render(await api('recycle-bin'));
  dialog.addEventListener('close', () => {});
  list.onclick = async event => {
    const restore = event.target.closest('[data-trash-restore]');
    const purge = event.target.closest('[data-trash-purge]');
    if (!restore && !purge) return;
    const [kind, id] = (restore?.dataset.trashRestore || purge?.dataset.trashPurge).split(':');
    try {
      if (restore) {
        await api('restore-content', {kind, id: Number(id)});
        toast('已恢复');
      } else {
        if (!confirm('永久删除后无法恢复，确定继续？')) return;
        await api('purge-content', {kind, id: Number(id)});
        toast('已永久删除');
      }
      await reload();
      store.posts = (await api('posts')).posts;
      await import('./articles.js').then(m => m.loadArticles(true));
      admin();
    } catch (error) { toast(error.message); }
  };
  const open = async () => {
    dialog.showModal();
    try { await reload(); } catch (error) { list.innerHTML = `<p class="small-label">${esc(error.message)}</p>`; }
  };
  // side 卡入口（动态 / 文章管理页各一个）
  return { open };
}

export function trashButtonsHTML() {
  return `<button class="text-link" data-open-trash type="button">回收站</button>`;
}
