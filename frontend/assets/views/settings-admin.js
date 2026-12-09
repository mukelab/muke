import { store } from '../lib/store.js';
import { api } from '../lib/api.js';
import { esc, toast, profileName, updateProfile } from '../lib/ui.js';
import { loadArticles } from './articles.js';
import { admin } from './admin.js';

export function settingsHTML() {
 return `<div class="settings-cols"><div class="settings-left"><form id="profile-form" class="panel"><span class="eyebrow">PROFILE</span><h2>空间资料</h2><div class="avatar-edit"><span class="avatar-edit-preview" id="avatar-preview">${store.state.profile.avatar ? `<img src="${esc(store.state.profile.avatar)}" alt="">` : esc(store.state.profile.name.slice(0,1))}</span><div class="avatar-edit-actions"><button class="secondary" type="button" id="avatar-upload">更换头像</button><button class="text-link" type="button" id="avatar-remove">移除头像</button></div><input type="file" id="avatar-input" accept="image/jpeg,image/png,image/webp,image/gif,image/avif" hidden></div><label>昵称<input name="name" maxlength="40" value="${profileName()}" required></label><label>用户名<input name="handle" maxlength="30" pattern="[a-zA-Z0-9_]+" value="${esc(store.state.profile.handle)}" required></label><div class="cover-edit"><div class="cover-edit-preview" id="cover-preview">${store.state.profile.cover ? `<img src="${esc(store.state.profile.cover)}" alt="">` : '<span class="small-label">未设置封面</span>'}</div><div class="cover-edit-actions"><label class="secondary" style="cursor:pointer">上传封面<input type="file" id="cover-input" accept="image/jpeg,image/png,image/webp,image/gif,image/avif" hidden></label><button class="text-link" type="button" id="cover-remove">移除封面</button></div></div><label>封面角标文字（选填）<input name="cover_badge" maxlength="30" value="${esc(store.state.options.cover_badge || '')}" placeholder="如：日常 / 灵感 / 风景，留空不显示"></label><label>个人介绍<textarea name="bio" maxlength="160" required>${esc(store.state.profile.bio)}</textarea></label><button class="secondary" type="submit">保存资料</button></form><form id="password-form" class="panel"><span class="eyebrow">SECURITY</span><h2>修改密码</h2><label>当前密码<input name="current" type="password" required autocomplete="current-password"></label><label>新密码<input name="next" type="password" required minlength="10" maxlength="200" autocomplete="new-password" placeholder="至少 10 位"></label><label>确认新密码<input name="confirm" type="password" required minlength="10" maxlength="200" autocomplete="new-password"></label><button class="secondary" type="submit">更新密码</button></form><div class="panel"><span class="eyebrow">BACKUP</span><h2>备份与恢复</h2><p class="small-label">导出全部动态 / 文章 / 设置 / 上传图片为 JSON；导入将整体替换内容（登录账号保留）。不含壁纸原图及插件业务表，完整备份请使用 CLI。</p><div class="panel-actions"><button class="secondary" id="backup-export" type="button">导出备份</button><button class="secondary" id="backup-import-btn" type="button">导入备份</button><input type="file" id="backup-file" accept="application/json" hidden></div></div></div></div>`;
}

export function bindSettingsAdmin() {
 const profileForm = document.querySelector('#profile-form');
 if (profileForm) profileForm.onsubmit = async e => {e.preventDefault();try{await api('profile',Object.fromEntries(new FormData(e.target)));store.state=await api('state');updateProfile();toast('空间资料已保存');}catch(error){toast(error.message);}};
 const passwordForm = document.querySelector('#password-form');
 if (passwordForm) passwordForm.onsubmit = async e => {
  e.preventDefault();
  const data = Object.fromEntries(new FormData(e.target));
  if (data.next !== data.confirm) { toast('两次输入的新密码不一致'); return; }
  try { await api('change-password', data); e.target.reset(); toast('密码已更新，下次登录使用新密码'); } catch (error) { toast(error.message); }
 };
 const avatarInput = document.querySelector('#avatar-input');
 if (avatarInput) {
  document.querySelector('#avatar-upload').onclick = () => avatarInput.click();
  avatarInput.onchange = async () => {
   const file = avatarInput.files[0];
   avatarInput.value = '';
   if (!file) return;
   if (file.size > 15 * 1024 * 1024) { toast('图片不能超过 15MB'); return; }
   toast('正在处理头像…');
   try {
    const data = new FormData();
    data.append('avatar', file);
    const response = await fetch('/api?action=save-avatar', {method: 'POST', headers: {'X-CSRF-Token': store.state.csrf}, body: data});
    const result = await response.json();
    if (!response.ok) throw new Error(result.error || '上传失败');
    store.state = await api('state');
    updateProfile();
    admin();
    toast('头像已更新');
   } catch (error) { toast(error.message); }
  };
  document.querySelector('#avatar-remove').onclick = async () => {
   try { await api('remove-avatar', {}); store.state = await api('state'); updateProfile(); admin(); toast('已恢复默认头像'); } catch (e) { toast(e.message); }
  };
 }
 const coverInput = document.querySelector('#cover-input');
 if (coverInput) {
  coverInput.onchange = async () => {
   const file = coverInput.files[0];
   coverInput.value = '';
   if (!file) return;
   if (file.size > 15 * 1024 * 1024) { toast('图片不能超过 15MB'); return; }
   toast('正在处理封面…（自动居中裁剪为 3:1）');
   try {
    const data = new FormData();
    data.append('cover', file);
    const response = await fetch('/api?action=save-cover', {method: 'POST', headers: {'X-CSRF-Token': store.state.csrf}, body: data});
    const result = await response.json();
    if (!response.ok) throw new Error(result.error || '上传失败');
    store.state = await api('state');
    admin();
    toast('封面已更新');
   } catch (error) { toast(error.message); }
  };
  document.querySelector('#cover-remove').onclick = async () => {
   try { await api('remove-cover', {}); store.state = await api('state'); admin(); toast('已移除封面'); } catch (e) { toast(e.message); }
  };
 }
 const backupBtn = document.querySelector('#backup-export');
 if (backupBtn) backupBtn.onclick = async () => {
  try {
   const data = await api('backup-export');
   const blob = new Blob([JSON.stringify(data)], {type: 'application/json'});
   const a = document.createElement('a');
   a.href = URL.createObjectURL(blob);
   a.download = `mkblog-backup-${new Date().toISOString().slice(0, 10)}.json`;
   a.click();
   URL.revokeObjectURL(a.href);
   toast('备份已下载');
  } catch (e) { toast(e.message); }
 };
 const backupFile = document.querySelector('#backup-file');
 if (backupFile) {
  document.querySelector('#backup-import-btn').onclick = () => backupFile.click();
  backupFile.onchange = async () => {
   const file = backupFile.files[0];
   backupFile.value = '';
   if (!file) return;
   if (!confirm('导入将整体替换现有动态 / 文章 / 设置（登录账号保留），确定继续？')) return;
   try {
    const response = await fetch('/api?action=backup-import', {method: 'POST', headers: {'Content-Type': 'application/json', 'X-CSRF-Token': store.state.csrf}, body: await file.text()});
    const result = await response.json();
    if (!response.ok) throw new Error(result.error || '导入失败');
    toast(`导入完成：${result.posts} 条动态、${result.articles} 篇文章`);
    store.state = await api('state');
    store.posts = (await api('posts')).posts;
    await loadArticles(true);
    admin();
   } catch (e) { toast(e.message); }
  };
 }
}
