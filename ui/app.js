'use strict';
const $ = (s) => document.querySelector(s),
  content = $('section'),
  modal = $('dialog'),
  pending = new Map(),
  system = matchMedia('(prefers-color-scheme:dark)');
let seq = 0,
  base,
  d,
  page = initial ? 2 : 0,
  selected = initial,
  target = initial,
  search = '',
  tab = '全部',
  choice = '',
  timer,
  drag,
  apps;
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => '&#' + c.charCodeAt(0) + ';');
const names = ['外观设置', '常规设置', '分类管理', '图标库', '应用与规则', '配置管理', '运行状态'];
const navIcons = ['appearance', 'settings', 'folder', 'library', 'rules', 'config', 'pulse'];
const paths = {
  appearance: 'M5 3.5h14A2.5 2.5 0 0 1 21.5 6v9a2.5 2.5 0 0 1-2.5 2.5H5A2.5 2.5 0 0 1 2.5 15V6A2.5 2.5 0 0 1 5 3.5ZM8 21h8m-4-3.5V21M3 14h18',
  settings: 'M3 6h3m5 0h10M3 12h11m5 0h2M3 18h5m5 0h8M6 6a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0M14 12a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0M8 18a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0',
  folder: 'M2.5 7A2.5 2.5 0 0 1 5 4.5h4l3 3h7A2.5 2.5 0 0 1 21.5 10v7A2.5 2.5 0 0 1 19 19.5H5A2.5 2.5 0 0 1 2.5 17ZM3 10.5h18',
  library: 'M5 3h3q2 0 2 2v3q0 2-2 2H5q-2 0-2-2V5q0-2 2-2ZM16 3h3q2 0 2 2v3q0 2-2 2h-3q-2 0-2-2V5q0-2 2-2ZM5 14h3q2 0 2 2v3q0 2-2 2H5q-2 0-2-2v-3q0-2 2-2ZM16 14h3q2 0 2 2v3q0 2-2 2h-3q-2 0-2-2v-3q0-2 2-2Z',
  rules: 'M5 8v7q0 3 3 3h7M5 10q0-4 4-4h6M2.5 5.5a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0M15 6a3 3 0 1 0 6 0 3 3 0 1 0-6 0M15 18a3 3 0 1 0 6 0 3 3 0 1 0-6 0',
  config: 'M6 3h9l5 5v10a3 3 0 0 1-3 3H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2ZM8 3v6h7V3M8 21v-7h8v7',
  pulse: 'M2 12h5l3.5-8 4 16 3-8H22',
  mode: 'M12 2.5a9.5 9.5 0 1 0 0 19 9.5 9.5 0 1 0 0-19ZM12 3v18m3-15v12m3-9v6',
  palette: 'M12 2.5a9.5 9.5 0 0 0 0 19c2.4 0 3-1.6 2-3.4-1.1-2.1.1-3.6 2.3-3.6H18c5.7 0 4.5-12-6-12ZM7 10h.6m2.6-3h.6m3.5.3h.6m2.3 3h.6',
  size: 'M9 4H4v5m11 11h5v-5M4 4l6 6m4 4 6 6M15 4h5v5M4 15v5h5',
  badge: 'M20 13v4a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3h4M14 6a4 4 0 1 0 8 0 4 4 0 1 0-8 0M8 12h3m-3 4h8',
  columns: 'M5 5h14q2 0 2 2v10q0 2-2 2H5q-2 0-2-2V7q0-2 2-2ZM9 5v14m6-14v14',
  spacing: 'M3 5v14M21 5v14M6 12h12M9 9l-3 3 3 3m6-6 3 3-3 3',
  opacity: 'M12 2C9 6 5 10 5 14a7 7 0 0 0 14 0c0-4-4-8-7-12ZM5 14h14m-12 3h10',
  background: 'M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2ZM3 17l6-6 5 5 3-3 4 4M14 9a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0',
  keyboard: 'M5 5h14q3 0 3 3v8q0 3-3 3H5q-3 0-3-3V8q0-3 3-3ZM6 9h.2m3.8 0h.2m3.8 0h.2m3.8 0h.2M6 12h.2m3.8 0h.2m3.8 0h.2m3.8 0h.2M8 15h8',
  power: 'M12 3v9M7 5.5a8.5 8.5 0 1 0 10 0',
  restore: 'M3 4v6h6M3 10a9 9 0 1 1 1 7M12 7v5l3 2',
  export: 'M12 15V3M7 8l5-5 5 5M4 14v4q0 2 2 2h12q2 0 2-2v-4',
  import: 'M12 3v12M7 10l5 5 5-5M4 14v4q0 2 2 2h12q2 0 2-2v-4',
  position: 'M4 7h16l-3-3M20 17H4l3 3',
  wifi: 'M2 8a15 15 0 0 1 20 0M5 12a10.5 10.5 0 0 1 14 0M8.5 16a5.5 5.5 0 0 1 7 0M12 19v.5',
  sound: 'M3 9h4l5-5v16l-5-5H3ZM15.5 9a4.5 4.5 0 0 1 0 6M18.5 6a8.5 8.5 0 0 1 0 12',
  collapse: 'M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2ZM9 4v16M16.5 9l-3 3 3 3',
  expand: 'M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2ZM9 4v16M13.5 9l3 3-3 3',
  down: 'M5 9l7 7 7-7',
  next: 'M9 5l7 7-7 7',
  plus: 'M5 12h14M12 5v14',
  edit: 'M4 15.5 16 3.5a2 2 0 0 1 3 0l1.5 1.5a2 2 0 0 1 0 3l-12 12L3 21Z M14 5.5l4.5 4.5',
  star: 'M12 2.5l3 6 6.7 1-4.9 4.7 1.2 6.7-6-3.2-6 3.2 1.2-6.7-4.9-4.7 6.7-1Z',
  check: 'M4 12l5 5L20 6',
  grip: 'M8 5v.3M16 5v.3M8 12v.3M16 12v.3M8 19v.3M16 19v.3',
};
const svg = (name, size = 19, filled = false) =>
  `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="${filled ? 'currentColor' : 'none'}" stroke="currentColor" stroke-width="${name === 'grip' ? 3 : 1.75}" stroke-linecap="round" stroke-linejoin="round"><path d="${paths[name]}"/></svg>`;
function rpc(action, args = {}) {
  return new Promise((resolve, reject) => {
    pending.set(++seq, { resolve, reject });
    chrome.webview.postMessage({ action, id: seq, ...args });
  });
}
chrome.webview.addEventListener('message', ({ data: r }) => {
  let p = pending.get(r.id);
  if (!p) return;
  pending.delete(r.id);
  if (r.error) p.reject(Error(r.error));
  else p.resolve(r.result);
});
function say(s) {
  const t = $('#toast');
  t.textContent = s;
  t.style.display = 'block';
  clearTimeout(timer);
  timer = setTimeout(() => (t.style.display = 'none'), 4200);
}
window.onunhandledrejection = (e) => (modal.open ? alert(e.reason.message) : say(e.reason.message));
window.onerror = (m) => say(m);
const group = (id = selected) => d.groups.find((g) => g.id === +id);
function dirty() {
  let changed = JSON.stringify(d) !== JSON.stringify(base);
  $('footer').hidden = !changed;
  $('#msg').textContent = '有未保存的修改';
  $('#save').disabled = $('#reset').disabled = !changed;
  chrome.webview.postMessage({ action: 'dirty', value: changed });
}
function theme() {
  document.documentElement.classList.toggle(
    'dark',
    d.theme === 'dark' || (d.theme === 'system' && system.matches),
  );
  chrome.webview.postMessage({ action: 'theme', dark: document.documentElement.classList.contains('dark') });
  let n = parseInt(accent.slice(1), 16),
    lum = 0.299 * (n >> 16) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255);
  document.documentElement.style.setProperty(
    '--accent',
    lum > 144 ? 'color-mix(in srgb,' + accent + ' 68%,black)' : accent,
  );
}
system.onchange = () => {
  theme();
  preview();
};
$('#toggle-nav').innerHTML = svg('collapse', 21);
$('#toggle-nav').onclick = function () {
  const compact = document.body.classList.toggle('compact-nav');
  this.innerHTML = svg(compact ? 'expand' : 'collapse', 21);
  this.setAttribute('aria-expanded', String(!compact));
  this.title = compact ? '展开侧栏' : '收起侧栏';
  this.setAttribute('aria-label', this.title);
};
function go(n) {
  clearTimeout(timer);
  $('#toast').style.display = 'none';
  resetLibrary();
  page = n;
  content.scrollTop = 0;
  render();
}
function render() {
  theme();
  if (!group()) selected = d.groups[0]?.id || 0;
  if (!group(target)) target = 0;
  $('nav').innerHTML = names
    .map(
      (n, i) =>
        (i === 5 ? '<hr>' : '') +
        `<button title="${n}" aria-label="${n}" class="${i === page ? 'on' : ''}" onclick="go(${i})">${svg(navIcons[i], 20)}<span>${n}</span></button>`,
    )
    .join('');
  $('main').classList.toggle('wide', [2, 3, 4].includes(page));
  $('h1').textContent = names[page];
  $('#tools').innerHTML = '';
  content.replaceChildren();
  [appearance, general, groups, library, assignments, config, statusPage][page]();
  dirty();
}
const btn = (t, fn, cl = '') => `<button class="${cl}" onclick="${fn}">${t}</button>`;
const row = (name, desc, control, icon) =>
  `<div class="row">${icon === undefined ? '' : svg(icon)}<div class="grow">${name}${desc ? '<p>' + desc + '</p>' : ''}</div><div class="pair">${control}</div></div>`;
const card = (...rows) => '<div class="card">' + rows.join('') + '</div>';
const opts = (list, val) =>
  list
    .map(
      ([id, text]) =>
        `<option value="${esc(id)}" ${String(id) === String(val) ? 'selected' : ''}>${esc(text)}</option>`,
    )
    .join('');
const select = (list, val, fn) => `<select onchange="${fn}">${opts(list, val)}</select>`;
const targets = () => d.groups.map((g) => [g.id, g.name]);
const toggle = (key, title) =>
  `<input aria-label="${title}" type="checkbox" ${d[key] ? 'checked' : ''} onchange="d.${key}=this.checked;dirty();preview()">`;
const range = (key, min, max, unit) =>
  `<input type="range" aria-label="${key}" min="${min}" max="${max}" value="${d.panel[key]}" oninput="d.panel.${key}=+this.value;this.nextSibling.textContent=this.value+'${unit}';dirty();preview()"><output>${d.panel[key]}${unit}</output>`;
const look = (id) => group(id)?.look || d.default_look;
const art = (l) => d.icons.find((i) => i.id === l.icon_id)?.art;
function picture(hex) {
  let c = document.createElement('canvas');
  c.width = c.height = 32;
  let ctx = c.getContext('2d'),
    im = ctx.createImageData(32, 32);
  for (let j = 0; j < 4096; j += 4) {
    let v = (k) => parseInt(hex.slice(2 * (j + k), 2 * (j + k) + 2), 16),
      a = v(3);
    im.data.set([(v(2) * 255) / a, (v(1) * 255) / a, (v(0) * 255) / a, a], j);
  }
  ctx.putImageData(im, 0, 0);
  return c.toDataURL();
}
function icon(l, size = 21) {
  let color = l.full_color ? null : l.icon_color || d.default_look.icon_color;
  if (!l.icon_id && l.glyph == null) l = d.default_look;
  let a = art(l),
    glyph = a?.kind === 'picture' ? `<img src="${picture(a.value)}">` : esc(a?.value || l.glyph || '⌃');
  if (color && a?.kind !== 'picture') {
    const c = document.createElement('canvas');
    c.width = 240;
    c.height = 72;
    const ctx = c.getContext('2d');
    ctx.font = '52px "Segoe UI Emoji","Segoe UI Symbol"';
    ctx.textBaseline = 'middle';
    let text = a?.value || l.glyph || '⌃',
      width = Math.min(240, Math.ceil(ctx.measureText(text).width) + 8);
    ctx.fillText(text, 4, 36);
    ctx.globalCompositeOperation = 'source-in';
    ctx.fillStyle = color;
    ctx.fillRect(0, 0, 240, 72);
    let out = document.createElement('canvas');
    out.height = 72;
    out.width = width;
    out.getContext('2d').drawImage(c, 0, 0);
    glyph = '<img style="width:auto;height:1.35em" src="' + out.toDataURL() + '">';
  }
  return `<span class="symbol ${color ? 'mono' : ''}" style="font-size:${size}px;color:${color || 'inherit'}">${glyph}</span>`;
}
let collapsed = false;
function togglePreview() {
  collapsed = !collapsed;
  preview();
  $('#preview button').focus({ preventScroll: true });
}
function preview() {
  if (!$('#preview')) return;
  let p = d.panel,
    l = page === 2 ? look(selected) : d.default_look;
  let bg =
    p.background ||
    (p.opacity < 100 && d.theme === 'system' ? '#777777' : null) ||
    (document.documentElement.classList.contains('dark') ? '#252525' : '#fafafa');
  let samples = ['🎧', '📧', '💬', '🗂️', '☁️', '🎵', '📷', '🌐', '📚', '🗓️'];
  $('#preview').innerHTML = `<button aria-expanded="${!collapsed}" onclick="togglePreview()">任务栏预览 ${svg(collapsed ? 'next' : 'down', 14)}</button><div class="fly" style="background:${
    bg +
    Math.round(p.opacity * 2.55)
      .toString(16)
      .padStart(2, '0')
  };grid-template-columns:repeat(${p.columns},minmax(22px,${40 + p.spacing}px))">${samples
    .slice(0, Math.min(p.columns * 2, Math.max(5, p.columns)))
    .map((s) => `<span style="line-height:${40 + p.spacing}px">${s}</span>`)
    .join(
      '',
    )}</div><div class="tray"><span class="tile" style="background:${(l.color || d.default_look.color || '#708090') + '38'}">${icon(l, p.size)}${d.show_counts ? '<small>5</small>' : ''}</span><span class="system-icons">${svg('wifi', 17)}${svg('sound', 17)}</span><span>14:28</span></div>`;
}
function color(obj, k) {
  let o = obj === 'd.panel' ? d.panel : look(+obj.slice(5, -1));
  return (
    `<input aria-label="颜色" type="color" value="${o[k] || '#5384ce'}" oninput="${obj}.${k}=this.value;dirty();preview()" onchange="render()">` +
    btn(o[k] ? '重置' : '自动', obj + '.' + k + '=null;render()')
  );
}
function lookRows(id) {
  let l = look(id),
    obj = 'look(' + id + ')';
  return (
    row(
      id ? '分类图标' : '默认图标',
      id && l.glyph == null && !l.icon_id ? '继承默认外观' : '彩色符号、单色符号或图片',
      icon(l) + btn('更换', 'picker(' + id + ')') + btn(id ? '继承' : '箭头', 'clearIcon(' + id + ')'),
      'library',
    ) +
    row(
      '显示模式',
      art(l)?.kind === 'picture' ? '图片保留原色' : '单色模式可指定颜色',
      select(
        [
          ['auto', id ? '继承' : '自动'],
          ['color', '彩色 Emoji'],
          ['mono', '单色符号'],
        ],
        l.full_color ? 'color' : l.icon_color ? 'mono' : 'auto',
        'setMode(' + id + ',this.value)',
      ) + (l.icon_color ? color(obj, 'icon_color') : ''),
      'mode',
    ) +
    row('图标底色', '在任务栏上以浅色衬底显示', color(obj, 'color'), 'palette')
  );
}
function setMode(id, value) {
  let l = look(id);
  l.full_color = value === 'color';
  l.icon_color = value === 'mono' ? accent : null;
  render();
}
function clearIcon(id) {
  let l = look(id);
  delete l.icon_id;
  l.glyph = id ? null : '';
  render();
}
function appearance() {
  $('#tools').innerHTML = select(
    [
      ['system', '跟随系统'],
      ['light', '浅色模式'],
      ['dark', '深色模式'],
    ],
    d.theme,
    'd.theme=this.value;render()',
  );
  content.innerHTML =
    '<div class="preview-wrap"><div class="preview" id="preview"></div></div><h3>分类图标</h3>' +
    card(
      lookRows(0),
      row('图标大小', '', range('size', 12, 26, ' px'), 'size'),
      row('显示应用数量', '', toggle('show_counts', '显示应用数量'), 'badge'),
    ) +
    '<h3>展开面板</h3>' +
    card(
      row('每行图标', '超过两行后可滚动查看', range('columns', 1, 10, ' 个'), 'columns'),
      row('额外间距', '', range('spacing', 0, 16, ' px'), 'spacing'),
      row('背景不透明度', '只调整背景，保留应用图标清晰度', range('opacity', 30, 100, '%'), 'opacity'),
      row('面板背景', '', color('d.panel', 'background'), 'background'),
    );
  preview();
}
function general() {
  content.innerHTML =
    card(
      row('登录时启动 TrayHome', '登录 Windows 后自动运行', toggle('auto_start', '登录时启动'), 'power'),
      row(
        '恢复上次分类',
        '原生模式启动时恢复已保存的应用归属',
        toggle('restore_on_start', '恢复上次分类'),
        'restore',
      ),
    ) +
    '<h3>全局快捷键</h3>' +
    card(
      ...(d.groups.length
        ? d.groups.map((g) => row(esc(g.name), '在后台运行时展开分类', keyEditor(g.id), 'keyboard'))
        : ['<div class="empty">请先在分类管理中新建分类</div>']),
    );
}
function keyEditor(id) {
  let [m, k] = (d.shortcuts[id] || 'Ctrl+Alt+').split(/\+(?=[^+]*$)/);
  return `<div class="pair" onchange="setKey(${id},this)">${select(
    ['Ctrl', 'Ctrl+Alt', 'Ctrl+Shift', 'Alt+Shift'].map((x) => [x, x.replaceAll('+', ' + ')]),
    m,
    '',
  )}<strong class="plus">+</strong>${select([['', '关闭'], ...[...'1234567890ABCDEFGHIJKLMNOPQRSTUVWXYZ'].map((x) => [x, x])], k, '')}</div>`;
}
function setKey(id, el) {
  let [m, k] = el.querySelectorAll('select');
  if (k.value) d.shortcuts[id] = m.value + '+' + k.value;
  else delete d.shortcuts[id];
  dirty();
}
function addGroup() {
  let n = 1;
  while (d.groups.some((g) => g.name === '新分类 ' + n)) n++;
  selected = d.next_id++;
  d.groups.push({ id: selected, name: '新分类 ' + n, look: {}, position: 'before_icons' });
  sortGroups();
  render();
  $('#name').select();
}
function sortGroups() {
  d.groups.sort((a, b) => Number(a.position === 'after_icons') - Number(b.position === 'after_icons'));
}
function drop(id) {
  let a = d.groups.indexOf(group(drag)),
    b = d.groups.indexOf(group(id));
  if (a < 0 || b < 0 || a === b) return;
  let g = group(drag);
  g.position = group(id).position;
  d.groups.splice(a, 1);
  d.groups.splice(b, 0, g);
  sortGroups();
  selected = g.id;
  drag = null;
  render();
}
function removeGroup() {
  if (!confirm('删除此分类及其规则？其中的应用将移出。')) return;
  d.groups = d.groups.filter((g) => g.id !== selected);
  d.rules = d.rules.filter((r) => r.group !== selected);
  delete d.shortcuts[selected];
  for (let [k, v] of Object.entries(d.placements)) if (v === selected) delete d.placements[k];
  render();
}
function groups() {
  $('#tools').innerHTML = btn(svg('plus', 16) + ' 新建分类', 'addGroup()', 'primary');
  let g = group();
  if (!g) {
    content.innerHTML = card('<div class="empty">新建一个分类，把常用应用放在一起。</div>');
    return;
  }
  content.innerHTML =
    `<div class="split"><div>${card(...d.groups.map((i) => `<div class="group ${i === g ? 'active' : ''}" draggable="true" ondragstart="drag=${i.id}" ondragend="drag=null" ondragover="event.preventDefault()" ondrop="drop(${i.id})" onclick="selected=${i.id};render()"><span class="handle">${svg('grip', 15)}</span>${icon(i.look)}<span class="grow" title="${esc(i.name)}">${esc(i.name)}</span></div>`))}<p>拖动分类调整顺序。跨侧拖放时会跟随目标位置。</p></div><div><div class="preview-wrap"><div class="preview" id="preview"></div></div>` +
    card(
      row(
        '分类名称',
        '',
        `<input id="name" value="${esc(g.name)}" oninput="group().name=this.value;$('.group.active .grow').textContent=this.value;dirty()">`,
        'edit',
      ),
      row(
        '位置',
        '',
        select(
          [
            ['before_icons', '托盘图标左侧'],
            ['after_icons', '托盘图标右侧'],
          ],
          g.position,
          'group().position=this.value;sortGroups();render()',
        ),
        'position',
      ),
      lookRows(g.id),
      row('快捷键', '', keyEditor(g.id), 'keyboard'),
    ) +
    `<div class="bar">${btn('管理应用', 'go(4)')}${btn('删除分类', 'removeGroup()', 'danger')}</div></div></div>`;
  const list = $('.split .card');
  const active = list.querySelector('.active');
  if (list.scrollHeight > list.clientHeight) {
    list.scrollTop = active.getBoundingClientRect().top - list.getBoundingClientRect().top;
  }
  preview();
}
let pickerOpen = false,
  managing = false;
const marked = new Set();
function resetLibrary() {
  managing = false;
  marked.clear();
  choice = search = '';
  tab = '全部';
}
function picker(id) {
  resetLibrary();
  target = id;
  pickerOpen = true;
  modal.showModal();
  library();
}
modal.onclose = () => {
  pickerOpen = false;
  modal.replaceChildren();
  resetLibrary();
  render();
};
function switchTab(t) {
  tab = t;
  search = choice = '';
  marked.clear();
  library();
}
function manage() {
  managing = !managing;
  choice = '';
  marked.clear();
  library();
}
function library() {
  const box = pickerOpen ? modal : content;
  const caption = pickerOpen
    ? `<h2 class="grow">选择图标 · ${esc(group(target)?.name || '默认图标')}</h2>`
    : `<span>应用到</span>${select([[0, '默认图标'], ...targets()], target, 'target=+this.value;grid()')}<span class="grow"></span>`;
  const add = managing ? '' : `<button class="add-toggle" aria-expanded="false" onclick="toggleAdd(this)">${svg('plus', 15)} 添加图标</button>`;
  box.innerHTML = `<div class="bar library-tools">${caption}${add}${btn(managing ? '完成' : '批量管理', 'manage()', managing ? 'on' : '')}${pickerOpen ? btn('关闭', 'modal.close()') : ''}</div>
 ${managing ? '' : `<div class="bar add-icons" hidden><input id="custom" class="grow" aria-describedby="notice" oninput="$('#notice').textContent=''" placeholder="粘贴 1–5 个 Emoji" aria-label="添加 Emoji" onkeydown="if(event.key==='Enter'&&!event.isComposing)customIcon()">${btn('添加 Emoji', 'customIcon()')}${btn('导入图片', "$('#pic').click()")}<input hidden type="file" id="pic" accept="image/png,image/jpeg,image/bmp,image/gif" onchange="upload(this.files[0]);this.value=''"></div>`}
 <small id="notice" role="status"></small>
 <div class="library-nav">${['全部', '收藏', '最近使用'].map((t) => btn(t, "switchTab('" + t + "')", t === tab ? 'on' : '')).join('')}<span class="grow"></span><input type="search" placeholder="搜索图标" aria-label="搜索图标" value="${esc(search)}" oninput="search=this.value;choice='';marked.clear();grid()"></div>
 <div class="tiles"></div>
 <div class="bar selection" id="chosen"></div>
`;
  grid();
}
function toggleAdd(button) {
  const panel = $('.add-icons');
  panel.hidden = !panel.hidden;
  $('#notice').textContent = '';
  button.setAttribute('aria-expanded', String(!panel.hidden));
  if (!panel.hidden) $('#custom').focus();
}
function entries() {
  const icons = d.icons.map((i) => ({
    id: 'i' + i.id,
    ref: i.id,
    n: i.name,
    s: i.art.kind === 'symbol' ? i.art.value : '',
  }));
  const list =
    tab === '全部'
      ? icons
      : (tab === '收藏' ? d.favorites : d.recent).map((id) => icons.find((i) => i.id === id)).filter(Boolean);
  return list.filter((x) => (x.n + ' ' + x.s).toLowerCase().includes(search.trim().toLowerCase()));
}
function pick(id) {
  if (managing) {
    if (marked.has(id)) marked.delete(id);
    else marked.add(id);
  } else {
    choice = id;
    // Keep the clicked button alive for keyboard focus and the second click.
    for (const button of $('.tiles').children) {
      const active = button.dataset.icon === id;
      button.classList.toggle('selected', active);
      button.setAttribute('aria-pressed', String(active));
    }
    updateSelection(entries());
    return;
  }
  grid();
}
function markAll() {
  const list = entries();
  if (marked.size === list.length) marked.clear();
  else list.forEach((i) => marked.add(i.id));
  grid();
}
function renderTiles(list) {
  const current = look(target);
  const used = current.icon_id || (current.glyph == null && d.default_look.icon_id);
  const tiles = $('.tiles'),
    scroll = tiles.scrollTop;
  tiles.innerHTML =
    list
      .map((i) => {
        const active = managing ? marked.has(i.id) : choice === i.id;
        return `<button data-icon="${i.id}" class="${active ? 'selected' : ''}" aria-pressed="${active}" title="${esc(i.n)}" onclick="pick('${i.id}')" ondblclick="if(!managing)useIcon()">${!managing && used === i.ref ? '<span class="used" title="当前图标">' + svg('check', 13) + '</span>' : ''}${icon({ icon_id: i.ref, full_color: true }, 25)}<small>${esc(i.n)}</small>${managing ? '<i class="tick">' + (active ? svg('check', 13) : '') + '</i>' : d.favorites.includes(i.id) ? '<i>' + svg('star', 13, true) + '</i>' : ''}</button>`;
      })
      .join('') ||
    `<div class="empty">${search ? '没有匹配的图标' : tab === '全部' ? '添加 Emoji 或导入图片开始使用' : tab === '收藏' ? '在「全部」中选择图标并点击收藏' : '使用过的图标将显示在这里'}</div>`;
  tiles.scrollTop = scroll;
}
function grid() {
  const list = entries();
  renderTiles(list);
  updateSelection(list);
}
function updateSelection(list) {
  const x = list.find((i) => i.id === choice);
  const current = icon(look(target));
  const label = x
    ? `<label class="icon-label">
        <span>当前 ${current} → 待应用 ${icon({ icon_id: x.ref, full_color: true })}</span>
        <span class="rename">
          <input id="icon-name" aria-label="图标库名称" title="点击修改图标名称，不影响分类名称" placeholder="图标名称" value="${esc(x.n)}">
          <span aria-hidden="true">${svg('edit', 15)}</span>
        </span>
      </label>`
    : '当前图标　' + current;
  $('#chosen').innerHTML = managing
    ? `<span class="grow">已选 ${marked.size} / ${list.length}</span>${btn(marked.size && marked.size === list.length ? '取消全选' : '全选', 'markAll()')}<button class="danger" onclick="deleteIcons()" ${marked.size ? '' : 'disabled'}>删除所选</button>`
    : `<span class="grow">${label}</span>${x ? btn(d.favorites.includes(x.id) ? svg('star', 15, true) + ' 已收藏' : svg('star', 15) + ' 收藏', 'favorite()') + btn('使用此图标', 'useIcon()', 'primary') : '<small>' + list.length + ' 个图标</small>'}`;
  if (x && !managing) bindIconName(x);
}
function bindIconName(x) {
  const item = d.icons.find((i) => i.id === x.ref);
  const input = $('#icon-name');

  let original = item.name;
  input.onfocus = () => {
    original = item.name;
    input.select();
  };
  function update(name) {
    item.name = name;
    const tile = $('.tiles [data-icon="' + x.id + '"]');
    tile.title = name;
    tile.querySelector('small').textContent = name;
    dirty();
  }
  input.oninput = () => {
    const name = [...input.value.replace(/[\u0000-\u001f\u007f-\u009f]/gu, '').trim()].slice(0, 48).join('');
    update(name || original);
  };
  function finish() {
    input.value = item.name;
    if (item.name !== original && search) {
      search = '';
      (pickerOpen ? modal : content).querySelector('.library-nav input').value = '';
      renderTiles(entries());
    }
    original = item.name;
  }
  input.onblur = finish;
  input.onkeydown = (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key !== 'Escape' && e.key !== 'Enter') return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Escape') update(original);
    finish();
    input.blur();
  };
}
function favorite() {
  d.favorites = d.favorites.includes(choice)
    ? d.favorites.filter((id) => id !== choice)
    : [choice, ...d.favorites];
  dirty();
  grid();
}
function useIcon() {
  const x = entries().find((i) => i.id === choice);
  if (!x) return;
  const l = look(target);
  l.icon_id = x.ref;
  l.glyph = null;
  d.recent = [x.id, ...d.recent.filter((id) => id !== x.id)].slice(0, 24);
  dirty();
  choice = '';
  if (pickerOpen) modal.close();
  else {
    grid();
    if (JSON.stringify(d) !== JSON.stringify(base)) say('已应用到草稿，保存后生效');
  }
}
function deleteIcons() {
  if (!marked.size) return;
  const removed = d.icons.filter((i) => marked.has('i' + i.id));
  const affected = (l) =>
    marked.has('i' + l.icon_id) || removed.some((i) => i.art.kind === 'symbol' && i.art.value === l.glyph);
  const groups = d.groups.filter((g) => affected(g.look));
  const reset = affected(d.default_look);
  if (
    !confirm(
      '从图标库删除选中的 ' +
        removed.length +
        ' 个图标？' +
        (reset ? '\n默认图标将恢复为彩色 📁。' : '') +
        (groups.length ? '\n' + groups.length + ' 个分类将改用默认图标。' : '') +
        '\n收藏和最近使用也会同步移除。',
    )
  )
    return;
  d.icons = d.icons.filter((i) => !marked.has('i' + i.id));
  d.favorites = d.favorites.filter((id) => !marked.has(id));
  d.recent = d.recent.filter((id) => !marked.has(id));
  for (const { look: l } of groups) {
    delete l.icon_id;
    l.glyph = null;
  }
  if (reset) {
    delete d.default_look.icon_id;
    Object.assign(d.default_look, { glyph: '📁', full_color: true, icon_color: null });
  }
  manage();
  dirty();
}
function nextIconName() {
  const taken = new Set(d.icons.map((i) => i.name.trim()));
  let n = 1;
  while (taken.has('自定义图标' + n)) n++;
  return '自定义图标' + n;
}
function insertIcon(kind, value) {
  let item = d.icons.find((i) => i.art.kind === kind && i.art.value === value);
  if (!item) {
    item = { id: d.next_icon_id++, name: nextIconName(), art: { kind, value } };
    d.icons.push(item);
  }
  return 'i' + item.id;
}
function showAdded(id, added) {
  resetLibrary();
  choice = id;
  dirty();
  library();
  $('#notice').textContent = added ? '已添加 ' + added + ' 个图标，重复项自动跳过。' : '图标已在库中。';
  $('.tiles .selected')?.scrollIntoView({ block: 'nearest' });
}
function addIcon(kind, value) {
  const before = d.icons.length;
  showAdded(insertIcon(kind, value), d.icons.length - before);
}
function parseEmoji(input) {
  const parts = Array.from(
    new Intl.Segmenter('zh', { granularity: 'grapheme' }).segment(input),
    (x) => x.segment,
  ).filter((s) => s.trim());
  if (!parts.length || parts.length > 5) throw Error('每次请添加 1–5 个 Emoji。');
  const emoji =
    /^(?:\p{Regional_Indicator}{2}|[0-9#*]\uFE0F?\u20E3|\p{Extended_Pictographic}\uFE0F?\p{Emoji_Modifier}?(?:\u200D\p{Extended_Pictographic}\uFE0F?\p{Emoji_Modifier}?)*(?:[\u{E0020}-\u{E007E}]+\u{E007F})?)$/u;
  if (parts.some((s) => !emoji.test(s) || [...s].length > 32))
    throw Error('请输入有效的 Emoji，可连续粘贴或用空格分隔。');
  return parts;
}
function customIcon() {
  let parts;
  try {
    parts = parseEmoji($('#custom').value);
  } catch (e) {
    $('#notice').textContent = e.message;
    return;
  }
  const before = d.icons.length;
  const ids = parts.map((s) => insertIcon('symbol', s));
  showAdded(ids.at(-1), d.icons.length - before);
}
async function upload(file) {
  if (!file) return;
  if (file.size > 8 * 1024 * 1024 || !/^image\/(png|jpeg|gif|bmp)$/.test(file.type))
    return alert('请选择 8 MiB 内的 PNG、JPG、GIF 或 BMP');
  let img = await createImageBitmap(file),
    c = document.createElement('canvas');
  c.width = c.height = 32;
  let ctx = c.getContext('2d'),
    factor = 32 / Math.max(img.width, img.height),
    w = img.width * factor,
    h = img.height * factor;
  ctx.drawImage(img, (32 - w) / 2, (32 - h) / 2, w, h);
  img.close();
  let p = ctx.getImageData(0, 0, 32, 32).data,
    hex = '';
  for (let j = 0; j < p.length; j += 4)
    for (let k of [2, 1, 0, 3])
      hex += Math.round(p[j + k] * (k === 3 ? 1 : p[j + 3] / 255))
        .toString(16)
        .padStart(2, '0');
  addIcon('picture', hex);
}
function addRule() {
  let keyword = $('#keyword').value.trim();
  if (!keyword) return say('请填写关键词');
  d.rules.push({ keyword, group: +$('#destination').value });
  render();
}
function assignments() {
  $('#tools').innerHTML = btn('刷新应用', 'apps=null;render()');
  content.innerHTML =
    '<h3>自动归类</h3>' +
    card(
      row('按名称或标识包含的关键词匹配', '第一条命中的规则生效。手动分配和移出优先于规则。', ''),
      ...d.rules.map((r, i) =>
        row(
          esc(r.keyword),
          '',
          select(targets(), r.group, `d.rules[${i}].group=+this.value;dirty();appRows()`) +
            btn('删除', `d.rules.splice(${i},1);render()`),
        ),
      ),
      d.groups.length
        ? `<div class="row"><input id="keyword" class="grow" placeholder="例如 music 或 微信" maxlength="60"><select id="destination">${opts(targets(), selected)}</select>${btn('添加规则', 'addRule()')}</div>`
        : '<div class="empty">先新建分类即可添加规则。</div>',
    ) +
    '<h3>托盘应用与已保存的归属</h3><div class="bar"><input class="grow" id="filter" placeholder="搜索应用" oninput="appRows()">' +
    select([['all', '所有分类'], ['free', '未分组'], ...targets()], 'all', 'appRows()').replace(
      '<select',
      '<select id="which"',
    ) +
    '</div><div id="apps">正在识别应用…</div>';
  if (apps) appRows();
  else
    rpc('apps')
      .then((a) => {
        apps = a;
        appRows();
      })
      .catch((e) => {
        apps = { rows: [], labels: {} };
        appRows();
        say(e.message);
      });
}
let records = [];
function appRows() {
  if (!$('#apps') || !apps) return;
  records = [...apps.rows];
  let known = new Set(records.flatMap((r) => r[2]));
  for (let k of new Set([...Object.keys(d.placements), ...d.excluded, ...Object.keys(apps.labels)]))
    if (!known.has(k)) records.push([k, apps.labels[k] || k, [k]]);
  let rows = records
    .map(([k, n, aliases], i) => {
      let id = aliases.map((a) => d.placements[a]).find(Boolean),
        manual = id || (d.excluded.includes(k) ? 'free' : 'auto');
      let match =
        manual === 'auto' &&
        d.rules.find((r) => (n + ' ' + k).toLowerCase().includes(r.keyword.toLowerCase()));
      let resolved = id || match?.group || 'free';
      if (
        !n.toLowerCase().includes($('#filter').value.toLowerCase()) ||
        ($('#which').value !== 'all' && $('#which').value !== String(resolved))
      )
        return '';
      return row(
        esc(n),
        [
          i < apps.rows.length ? '当前可见' : '保存的记录',
          group(resolved)?.name || '未分组',
          match ? '规则匹配' : '',
        ]
          .filter(Boolean)
          .map(esc)
          .join(' · '),
        select(
          [['auto', '按规则归类'], ['free', '移出分组'], ...targets()],
          manual,
          `moveApp(${i},this.value)`,
        ),
      );
    })
    .join('');
  $('#apps').innerHTML = card(rows || '<div class="empty">未找到应用，可展开系统隐藏区后刷新。</div>');
}
function moveApp(i, v) {
  let [k, n, aliases] = records[i];
  for (let a of aliases) delete d.placements[a];
  d.excluded = d.excluded.filter((x) => !aliases.includes(x));
  if (v === 'free') d.excluded.push(k);
  else if (v !== 'auto') d.placements[k] = +v;
  dirty();
  appRows();
}
async function config() {
  content.innerHTML =
    card(
      row('导出配置', '包含图标、应用标识和快捷键，分享前请检查隐私。', btn('导出 JSON', 'exportData()'), 'export'),
      row('导入配置', '先载入草稿，点击保存后生效。', btn('选择文件', "restore('import')"), 'import'),
    ) + '<h3>自动备份</h3><p>每次修改已保存的配置前保留快照，最近 10 份可恢复。</p><div id="history"></div>';
  let files = await rpc('history');
  if (!$('#history')) return;
  $('#history').innerHTML = card(
    files
      .map((f) =>
        row(
          new Date(+f.slice(5, 18)).toLocaleString('zh-CN'),
          '本地备份',
          btn('载入', "restore('restore','" + f + "')"),
          'restore',
        ),
      )
      .join('') || '<div class="empty">还没有历史备份</div>',
  );
}
async function restore(action, file) {
  let data = await rpc(action, { file });
  if (data && confirm('用这份配置替换当前草稿？保存后才会生效。')) {
    d = data;
    apps = null;
    go(0);
    say('已载入草稿，请检查后保存');
  }
}
async function exportData() {
  if (await rpc('export', { text: JSON.stringify(d, null, 2) })) say('已导出当前草稿');
}
async function inspectLayout(){
  if (!confirm('将更新已加载的托盘 DLL 所在目录中的 trayhome-tree.txt。文件仅保存在本机，分享前请检查内容。'))return;
  try {
    const path=await rpc('inspect');
    alert('控件树已保存到\n'+path);
  } catch(e){say(e.message);}
}
async function statusPage() {
  $('#tools').innerHTML = btn('导出控件树','inspectLayout()')+' '+btn('重新检测', 'render()');
  content.innerHTML =
    card(row('TrayHome /*VERSION*/', 'Windows x64 · 本地检测', '', 'pulse'), '<pre>正在检测…</pre>') +
    card(
      row('图标资源', '初始提供 30 个常用应用图标。具体字形由系统字体决定。', '', 'library'),
      row('兼容模式', '使用菜单管理分类。原生箭头、面板外观和拖放仅在原生模式下可用。', '', 'appearance'),
    );
  let s = await rpc('status').catch((e) => '检测失败 · ' + e.message);
  if ($('pre')) $('pre').textContent = s;
}
$('#reset').onclick = async () => {
  if (confirm('放弃当前修改并重新载入？')) await load();
};
async function save() {
  document.body.inert = true;
  try {
    let keys = Object.values(d.shortcuts);
    if (new Set(keys).size !== keys.length) throw Error('快捷键重复，请在常规设置中调整');
    let result = await rpc('save', { base, data: d });
    base = result.data;
    d = structuredClone(base);
    apps = null;
    render();
    say(
      result.failed > 0
        ? result.failed + ' 个快捷键被占用，请更换'
        : result.failed < 0
          ? '已保存，启动后台后应用'
          : '已保存设置',
    );
  } finally {
    document.body.inert = false;
  }
}
$('#save').onclick = save;
async function load() {
  base = await rpc('load');
  d = structuredClone(base);
  apps = null;
  render();
}
load().catch((e) => {
  say(e.message);
  content.innerHTML = '<p>无法读取配置，请检查配置文件或备份。</p>';
});
