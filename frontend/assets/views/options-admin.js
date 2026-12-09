import { settingGroups } from '../lib/api-contract.js';
import { store } from '../lib/store.js';
import { api } from '../lib/api.js';
import { esc, toast } from '../lib/ui.js';
import { admin } from './admin.js';

export function optionsFormHTML() {
 return `<form id="options-form" class="panel options-panel"><span class="eyebrow">SITE OPTIONS</span><h2>站点参数</h2><p class="small-label">保存即生效；未改动的项沿用配置文件默认值。</p>${
 settingGroups.map(([group, fields]) => `<div class="option-group"><h4>${group}</h4><div class="options-grid">${fields.map(([k, label, type, hint, options]) => options ? `<label>${label}<select name="${k}">${options.map(([v, l]) => `<option value="${v}" ${(store.state.options?.[k] ?? '') === v ? 'selected' : ''}>${l}</option>`).join('')}</select></label>` : `<label>${label}<input name="${k}" type="${type}" value="${esc(String(store.state.options?.[k] ?? ''))}" placeholder="${hint}"></label>`).join('')}</div></div>`).join('')
}<button class="secondary" type="submit">保存站点参数</button></form>`;
}

export function bindOptionsAdmin() {
 const optionsForm = document.querySelector('#options-form');
 const syncFeedTimeUI = () => {
  if (!optionsForm) return;
  const sel = optionsForm.querySelector('select[name=feed_time_style]');
  if (!sel) return;
  const show = sel.value === 'custom';
  const custom = optionsForm.querySelector('input[name=feed_time_custom]')?.closest('label');
  if (custom) custom.style.display = show ? '' : 'none';
  const legend = optionsForm.querySelector('[data-feed-legend]');
  if (legend) legend.style.display = show ? '' : 'none';
 };
 if (optionsForm) syncFeedTimeUI();
 if (optionsForm) optionsForm.addEventListener('change', syncFeedTimeUI);
 if (optionsForm) optionsForm.onsubmit = async e => {
  e.preventDefault();
  try {
   const fd = new FormData(e.target);
   const hk = e.target.querySelector('input[name=feed_hide_time]');
   if (hk) fd.set('feed_hide_time', hk.checked ? '1' : '0');
   await api('save-settings', Object.fromEntries(fd));
   store.state = await api('state');
   toast('站点参数已保存');
   admin();
  } catch (error) { toast(error.message); }
 };
}
