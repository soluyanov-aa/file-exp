'use strict'
let seq = 0,
  pending = new Map(),
  timer

function request(op, args = {}) {
  const id = ++seq
  return new Promise((ok, fail) => {
    pending.set(id, {
      ok,
      fail
    })
    window.ipc.postMessage(JSON.stringify({
      id,
      op,
      ...args
    }))
  })
}
window.reply = (id, value, error) => {
  const p = pending.get(id)
  pending.delete(id)
  if (p) error ? p.fail(Error(error)) : p.ok(value)
}

function frame(name) {
  if (name === 'close' && working) return toast('Дождитесь завершения операции')
  window.ipc.postMessage(JSON.stringify({
    op: 'window',
    name
  }))
}

function toast(text, ms = 3000) {
  clearTimeout(timer)
  $('#toast').textContent = text
  $('#toast').hidden = !text
  if (ms) timer = setTimeout(() => $('#toast').hidden = true, ms)
}
window.onunhandledrejection = e => toast(e.reason.message)
window.onerror = (msg, url, line) => toast(msg + ' · ' + line, 8000)
const titles = {
  '@home': 'Главная',
  '@pc': 'Этот компьютер',
  '@stars': 'Избранное',
  '@gallery': 'Галерея'
}
const virtual = path => !!titles[path]
const label = path => titles[path] || data?.places.find(f => f.path == path)?.name || data?.drives.find(f => f
  .path == path)?.name || path?.split(/[\\/]/).filter(Boolean).pop() || path
const placeIcon = path => virtual(path) ? path.slice(1) : data?.places.find(f => f.path == path)?.icon || data
  ?.drives.find(f => f.path == path)?.icon || 'folder'
const btn = (a, ic, title, text = '', extra = '', size = 18) =>
  `<button data-act="${a}" title="${esc(title)}" aria-label="${esc(title)}" ${extra}>${ic?icon(ic,size):''}${text?'<span>'+esc(text)+'</span>':''}${['new','sort','view'].includes(a)?icon('down',12):''}</button>`
const sep = '<div class="sep"></div>',
  space = '<div class="space"></div>'
const bytes = n => {
  if (n == null) return ''
  let i = 0
  while (n >= 1024 && i < 4) {
    i++;
    n /= 1024
  }
  return n.toLocaleString('ru-RU', {
    maximumFractionDigits: i && n < 100 ? 1 : 0
  }) + ' ' + ['Б', 'КБ', 'МБ', 'ГБ', 'ТБ'][i]
}
const dateFmt = new Intl.DateTimeFormat('ru-RU', {
  day: '2-digit',
  month: '2-digit',
  year: 'numeric',
  hour: '2-digit',
  minute: '2-digit'
})
const date = n => n ? dateFmt.format(n * 1000).replace(',', '') : ''
const kind = f => f.link ? 'Ссылка' : f.dir ? 'Папка' : f.ext ? 'Файл ' + f.ext.toUpperCase() : 'Файл'
const collator = new Intl.Collator('ru', {
  numeric: true,
  sensitivity: 'base'
})
let tabs = [],
  tab, data, loadId = 0,
  selected = new Set(),
  anchor, items = [],
  clip, side = true, sidebarCollapsed,
  details = false,
  collapsed = new Set(),
  working = false
const main = $('main'),
  search = $('#search'),
  address = $('#path'),
  menu = $('#menu'),
  dialog = $('#dialog')
const chosen = () => items.filter(f => selected.has(f.path))
const one = () => selected.size === 1 ? chosen()[0] : null
const normal = () => !virtual(tab.path) && !tab.deep

function newTab(path = '@home') {
  const t = {
    path,
    back: [],
    forward: [],
    sort: '',
    desc: false,
    view: path == '@gallery' ? 'grid' : 'list',
    deep: '',
    filter: '',
    scroll: 0
  }
  tabs.push(t)
  switchTab(t)
}

function switchTab(t) {
  if (tab) tab.scroll = main.scrollTop
  if (t !== tab) {
    selected.clear();
    anchor = null
  }
  tab = t
  showTabs()
  load(t.path, t.deep, 'restore')
}

function closeTab(t) {
  if (tabs.length === 1) return frame('close')
  const i = tabs.indexOf(t)
  tabs.splice(i, 1)
  if (tab === t) switchTab(tabs[Math.min(i, tabs.length - 1)])
  else showTabs()
}

function showTabs() {
  $('#tabs').innerHTML = tabs.map((t, i) =>
    `<div class="tab ${tab===t?'current':''}" data-tab="${i}" title="${esc(t.path)}">${glyph(placeIcon(t.path),19)}<span class="clip">${esc(label(t.path))}</span>${btn('closeTab','close','Закрыть вкладку (Ctrl+W)','','',13)}</div>`
    ).join('')
  $('.tab.current')?.scrollIntoView({
    block: 'nearest',
    inline: 'nearest'
  })
}

function go(path) {
  if (path) load(path, '', 'go')
}
async function load(path = tab.path, deep = tab.deep, mode = 'refresh', select = []) {
  const id = ++loadId
  const oldScroll = main.scrollTop
  if (mode === 'restore') main.inert = true
  const wait = setTimeout(() => {
    if (id === loadId) toast('Чтение папки…', 0)
  }, 350)
  try {
    const next = await request('list', {
      path,
      name: deep
    })
    if (id !== loadId) return
    stopMeasuring()
    if (mode === 'go' && (next.path !== tab.path || deep !== tab.deep)) {
      tab.back.push([tab.path, tab.deep, oldScroll])
      tab.forward = []
    }
    if (mode === 'back' || mode === 'forward') {
      tab[mode === 'back' ? 'forward' : 'back'].push([tab.path, tab.deep, oldScroll])
      tab.scroll = tab[mode].pop()[2]
    }
    if (!['restore', 'refresh'].includes(mode)) {
      tab.filter = ''
      tab.sort = ''
      tab.desc = false
      if (next.path == '@gallery') tab.view = 'grid'
      else if (tab.path == '@gallery') tab.view = 'list'
    }
    data = next
    tab.path = next.path
    tab.deep = deep
    search.value = deep || tab.filter
    search.placeholder = 'Поиск: ' + label(tab.path)
    selected = new Set(select)
    anchor = null
    document.body.classList.toggle('dark', data.settings.dark)
    document.body.classList.toggle('compact', data.settings.compact)
    showTabs();
    showNav();
    showSide();
    showFiles()
    main.scrollTop = mode == 'refresh' ? oldScroll : mode == 'go' ? 0 : tab.scroll
    if (select.length) main.querySelector('.sel')?.scrollIntoView({
      block: 'nearest'
    })
  } catch (e) {
    if (id !== loadId) return
    if (!data || mode === 'restore' && tab.path != '@home') {
      if (path !== '@home') await load('@home', '', 'go')
      else $('#files').textContent = e.message
    }
    toast(e.message)
  } finally {
    clearTimeout(wait)
    if (id === loadId) main.inert = false
    if (id === loadId && $('#toast').textContent === 'Чтение папки…') toast('')
  }
}

function historyGo(key) {
  const target = tab[key].at(-1)
  if (target) load(target[0], target[1], key)
}

function showNav() {
  $('#history').innerHTML = btn('back', 'back', 'Назад (Alt+←)', '', tab.back.length ? '' : 'disabled') +
    btn('forward', 'forward', 'Вперёд (Alt+→)', '', tab.forward.length ? '' : 'disabled') +
    btn('up', 'up', 'На уровень выше (Alt+↑)', '', tab.deep || !virtual(tab.path) ? '' : 'disabled') + btn(
      'refresh', 'refresh', 'Обновить (F5)')
  const crumb = (p, text, ic = '') =>
    `<button data-go="${esc(p)}">${ic?glyph(ic,19):''}<span class="clip">${esc(text)}</span></button>`
  const arrow = icon('next', 13)
  const c = $('#crumbs')
  c.innerHTML = virtual(tab.path) ? crumb(tab.path, '', placeIcon(tab.path)) + arrow + crumb(tab.path, label(
      tab.path)) + arrow :
    crumb('@pc', '', 'pc') + arrow + data.crumbs.map(x => crumb(x.path, label(x.path) || x.name)).join(
    arrow) + arrow
  // Collapse whole path components instead of cutting through a folder name.
  if (!virtual(tab.path) && !address.hidden) return
  if (c.scrollWidth > c.clientWidth && data.crumbs.length) {
    const tail = data.crumbs.slice()
    do {
      tail.shift()
      c.innerHTML = btn('parents', 'more', 'Родительские папки') + arrow +
        tail.map(x => crumb(x.path, label(x.path) || x.name)).join(arrow) + arrow
    } while (c.scrollWidth > c.clientWidth && tail.length > 1)
  }
}

function editAddress() {
  $('#crumbs').hidden = true
  address.hidden = false
  address.value = virtual(tab.path) ? data.home : tab.path
  address.focus();
  address.select()
}
address.onblur = () => {
  address.hidden = true;
  $('#crumbs').hidden = false;
  showNav()
}
window.onresize = () => {
  if (data && address.hidden) showNav()
}
address.onkeydown = e => {
  if (e.key === 'Escape') address.blur()
  if (e.key === 'Enter') {
    go(address.value);
    address.blur()
  }
}
$('#address').onclick = e => {
  if (!e.target.closest('button,input')) editAddress()
}

const sidebar = $('#sidebar'), sideToggle = $('#toggleSidebar'), sideHint = $('#sideHint')
let hintTimer, foldTimer

function hideSideHint() {
  clearTimeout(hintTimer)
  sideHint.hidden = true
}

function showSideHint(event) {
  const button = event.target.closest('button')
  if (!sidebarCollapsed || !button || !menu.hidden) return
  hideSideHint()
  hintTimer = setTimeout(() => {
    if (!button.isConnected || sidebar.hidden) return
    const rect = button.getBoundingClientRect()
    sideHint.textContent = button.getAttribute('aria-label')
    sideHint.hidden = false
    sideHint.style.top = Math.min(innerHeight - sideHint.offsetHeight - 6,
      rect.top + (rect.height - sideHint.offsetHeight) / 2) + 'px'
  }, 180)
}

sidebar.addEventListener('mouseover', showSideHint)
sidebar.addEventListener('focusin', showSideHint)
for (const event of ['mouseout', 'focusout', 'pointerdown', 'scroll']) {
  sidebar.addEventListener(event, hideSideHint, true)
}
window.addEventListener('blur', hideSideHint)
window.addEventListener('resize', hideSideHint)

function applySidebar() {
  hideSideHint()
  sidebar.hidden = !side
  sidebar.classList.toggle('folded', sidebarCollapsed)
  const expanded = side && !sidebarCollapsed
  const label = expanded ? 'Свернуть область навигации' : 'Развернуть область навигации'
  sideToggle.disabled = false
  sideToggle.innerHTML = icon(expanded ? 'fold' : 'unfold', 19)
  sideToggle.setAttribute('aria-expanded', String(expanded))
  sideToggle.setAttribute('aria-label', label)
  sideToggle.title = label + (window.customFrame ? ' (⌘B)' : ' (Ctrl+B)')
  for (const button of sidebar.querySelectorAll('button')) {
    if (sidebarCollapsed) button.removeAttribute('title')
    else button.title = button.getAttribute('aria-label')
  }
}

function toggleSidebar() {
  sidebarCollapsed = side && !sidebarCollapsed
  side = true
  sidebar.classList.add('can-animate')
  applySidebar()
  // End the transition even if WebKit pauses its animation clock in the background.
  clearTimeout(foldTimer)
  foldTimer = setTimeout(() => {
    for (const transition of sidebar.getAnimations({subtree: true})) transition.finish()
    sidebar.classList.remove('can-animate')
  }, 220)
  // Persist separately so changing the panel never reloads the file list.
  request('sidebar', {flag: sidebarCollapsed}).catch(error =>
    toast('Не удалось сохранить вид панели. ' + error.message))
}

function showSide() {
  sidebarCollapsed ??= data.settings.sidebar_collapsed

  function link(f, sub = false, pin = false) {
    return `<button data-go="${esc(f.path)}" class="${tab.path===f.path?'on ':''}${sub?'sub':''}" aria-label="${esc(f.name)}">${f.path=='@pc'?'<span class="arrow" data-act="drives">'+icon(collapsed.has('drives')?'next':'down',12)+'</span>':''}${glyph(f.icon,20)}<span class="clip">${esc(f.name)}</span>${pin?'<span class="pin">'+icon('pin',14)+'</span>':''}</button>`
  }
  $('#links').innerHTML = ['@home', '@gallery', '@stars'].map(p => link({
      path: p,
      name: label(p),
      icon: placeIcon(p)
    })).join('') +
    '<hr>' + data.pins.map(p => link(p, false, true)).join('') + '<hr>' + link({
      path: '@pc',
      name: titles['@pc'],
      icon: 'pc'
    }) +
    (collapsed.has('drives') ? '' : data.drives.map(d => link(d, true)).join('')) +
    link({
      path: data.home,
      name: label(data.home),
      icon: 'user'
    }, true)
  $('#options').innerHTML = btn('settings', 'gear', 'Параметры', 'Параметры')
  applySidebar()
}

function showTools() {
  const oneFile = one(),
    active = selected.size && !chosen().some(protectedPath) ? '' : 'disabled'
  $('#tools').innerHTML = btn('new', 'new', 'Создать', 'Создать', normal() || tab.path === '@home' ? '' :
      'disabled') + sep +
    btn('cut', 'cut', 'Вырезать (Ctrl+X)', '', active) + btn('copy', 'copy', 'Копировать (Ctrl+C)', '',
      active) +
    btn('paste', 'paste', 'Вставить (Ctrl+V)', '', clip && normal() ? '' : 'disabled') +
    btn('rename', 'rename', 'Переименовать (F2)', '', oneFile && !protectedPath(oneFile) ? '' : 'disabled') +
    btn('star', 'star', 'Избранное', '', oneFile ? data.settings.stars.includes(oneFile.path) ? 'class="on"' :
      '' : 'disabled') +
    btn('trash', 'trash', 'В корзину (Delete)', '', active) + sep +
    btn('sort', 'sort', 'Сортировка', 'Сортировка') + btn('view', 'list', 'Вид', 'Вид') + sep +
    btn('more', 'more', 'Дополнительно') + space + btn('details', 'details', 'Сведения (Alt+P)', 'Сведения',
      details ? 'class="on"' : '')
  $('#views').innerHTML = btn('list', 'list', 'Таблица', '', tab.view == 'list' ? 'class="on"' : '', 16) +
    btn('grid', 'grid', 'Значки', '', tab.view == 'grid' ? 'class="on"' : '', 16)
}
const thumbCache = new Map()
const thumbs = new IntersectionObserver(entries => {
  for (const e of entries)
    if (e.isIntersecting) {
      const el = e.target
      thumbs.unobserve(el)
      const f = items[+el.dataset.thumb]
      if (!f) continue
      const key = f.path + ':' + f.modified
      const display = src => {
        if (src && el.isConnected) el.outerHTML = '<img alt="" src="' + src + '">'
      }
      if (thumbCache.has(key)) display(thumbCache.get(key))
      else request('thumb', {
        path: f.path
      }).then(src => {
        if (thumbCache.size > 100) thumbCache.delete(thumbCache.keys().next().value)
        thumbCache.set(key, src)
        display(src)
      }).catch(() => {})
    }
}, {
  root: main
})

const measurable = f => f?.dir && !f.link && f.icon !== 'drive'
let sizeTask = null

function stopMeasuring() {
  if (!sizeTask) return
  clearTimeout(sizeTask.timer)
  window.ipc.postMessage(JSON.stringify({op: 'cancelSize'}))
  sizeTask = null
}

function sizeText(f) {
  if (!f.dir) return bytes(f.size)
  if (!measurable(f)) return ''
  if (f.sizeError) return 'Недоступно'
  if (f.stats) return (f.stats.skipped ? '≥ ' : '') + bytes(f.size)
  return sizeTask?.file === f ? 'Подсчёт…' : '—'
}

function sizeHint(f) {
  if (f.sizeError) return f.sizeError
  if (!f.stats) return 'Выберите папку для подсчёта размера'
  return f.size.toLocaleString('ru-RU') + ' байт' +
    (f.stats.skipped ? ' · Пропущено: ' + f.stats.skipped : '')
}

function paintSize(f) {
  const cell = main.querySelector('[data-i="' + items.indexOf(f) + '"] .file-size')
  if (cell) {
    cell.textContent = sizeText(f)
    cell.title = sizeHint(f)
  }
}

function measureFolder(f) {
  if (sizeTask && sizeTask.file === f) return
  if (sizeTask) {
    const previous = sizeTask.file
    stopMeasuring()
    paintSize(previous)
  }
  if (!measurable(f) || f.stats) return
  delete f.sizeError
  const task = sizeTask = {file: f}
  paintSize(f)
  // Avoid starting a long scan for an ordinary double-click to open a folder.
  task.timer = setTimeout(async () => {
    try {
      const stats = await request('folderSize', {path: f.path})
      if (sizeTask !== task || !stats) return
      f.stats = stats
      f.size = stats.size
    } catch (error) {
      if (sizeTask !== task) return
      f.sizeError = error.message
    }
    sizeTask = null
    paintSize(f)
    showStatus()
    showDetails(f)
  }, 250)
}

function renderFile(f, tile = false) {
  const idx = items.push(f) - 1
  const attrs = `data-i="${idx}" title="${esc(f.path)}"`
  const art = fileIcon(f, tile ? 90 : 24)
  const pic = f.icon === 'image' ? `<span data-thumb="${idx}">${art}</span>` : art
  const cut = clip?.cut && clip.paths.includes(f.path) ? ' cut' : ''
  if (tile)
  return `<div ${attrs} class="tile${cut}"><div class="art">${pic}</div><span>${esc(f.name)}</span></div>`
  const info = virtual(tab.path) || tab.deep ? label(f.parent) : kind(f)
  const hint = measurable(f) ? `title="${esc(sizeHint(f))}"` : ''
  return `<div ${attrs} class="row${cut}"><div class="name">${pic}<span class="clip">${esc(f.name)}</span>${f.link?icon('link',14):''}</div><div class="clip">${esc(info)}</div><div class="clip">${date(f.modified)}</div><div class="clip file-size" ${hint}>${sizeText(f)}</div></div>`
}
const columns = () => ({
  name: 'Имя',
  [virtual(tab.path) || tab.deep ? 'parent' : 'type']: virtual(tab.path) || tab.deep ? 'Расположение' :
    'Тип',
  modified: 'Дата изменения',
  size: 'Размер'
})

function listing(files) {
  const key = tab.sort
  if (key) files.sort((a, b) => {
    if (a.dir !== b.dir) return a.dir ? -1 : 1
    if (key === 'size' && (a.size == null || b.size == null))
      return Number(a.size == null) - Number(b.size == null)
    const val = f => key === 'type' ? kind(f) : key === 'parent' ? label(f.parent) : f[key]
    return (['modified', 'size'].includes(key) ? val(a) - val(b) : collator.compare(val(a), val(b))) * (
      tab.desc ? -1 : 1)
  })
  const grid = tab.view === 'grid'
  const head = grid ? '' : '<div class="tablehead">' + Object.entries(columns()).map(([k, v]) =>
    `<button data-sort="${k}">${v}${k===key?icon(tab.desc?'down':'up',12):''}</button>`).join('') + '</div>'
  const empty = tab.filter || tab.deep ? 'Совпадений нет' : ({
    '@home': 'Недавних файлов пока нет',
    '@stars': 'Нет избранных файлов',
    '@gallery': 'Фотографий пока нет'
  })[tab.path] || 'Папка пуста'
  const help = tab.path === '@stars' ? 'Выберите файл или папку и нажмите на звезду.' : tab.path ===
    '@gallery' ? 'Здесь появятся изображения из папок «Изображения», «Загрузки» и «Рабочий стол».' : ''
  return head + (files.length ?
    `<div class="${grid?'tiles':'rows'}">${files.map(f=>renderFile(f,grid)).join('')}</div>` :
    `<div class="empty">${glyph(tab.filter||tab.deep?'folder':placeIcon(tab.path),58)}<strong>${empty}</strong>${tab.filter||tab.deep?'':help}</div>`
    )
}

function section(id, name, content) {
  const closed = collapsed.has(id)
  return `<div class="${id}"><button class="sectionTitle" data-act="${id}">${icon(closed?'next':'down',15)}${name}</button>${closed?'':content()}</div>`
}

function showFiles() {
  thumbs.disconnect()
  items = []
  const filter = tab.filter.toLowerCase()
  let files = data.items.filter(f => f.name.toLowerCase().includes(filter))
  if (!virtual(tab.path) && !tab.sort) {
    tab.sort = 'name';
    tab.desc = false
  }
  if (tab.path === '@pc' && filter && !tab.deep) files = [...data.drives, ...data.places].filter(f => f.name
    .toLowerCase().includes(filter))
  if (tab.path === '@home' && filter && !tab.deep) files.unshift(...data.pins.filter(f => f.name.toLowerCase()
    .includes(filter)))
  let html = ''
  if (tab.path === '@home' && !tab.deep && !filter) {
    if (data.pins.length) html += section('quickAccess', 'Быстрый доступ', () => '<div class="tiles quick">' +
      data.pins.map(f => renderFile(f, true)).join('') + '</div>')
    html += section('recent', 'Недавние', () => listing(files))
  } else if (tab.path === '@pc' && !tab.deep && !filter) {
    html = section('volumes', 'Устройства и диски', () => '<div class="drives">' + data.drives.map(f =>
      `<div class="drive" data-i="${items.push(f)-1}">${glyph('drive',54)}<div>${esc(f.name)}${f.total?`<div class="meter"><i style="width:${100-100*f.free/f.total}%"></i></div><small>${bytes(f.free)} свободно из ${bytes(f.total)}</small>`:''}</div></div>`
      ).join('') + '</div>')
    html += section('places', 'Папки', () => '<div class="tiles quick">' + data.places.map(f => renderFile(f,
      true)).join('') + '</div>')
  } else {
    if (tab.deep) html += '<div class="bar">Результаты поиска ' + btn('cancelSearch', 'close',
      'Закрыть поиск') + '</div>'
    else if (virtual(tab.path) && !filter) html += '<div class="sectionTitle">' + esc(label(tab.path)) +
      '</div>'
    html += listing(files)
  }
  $('#files').innerHTML = html
  document.querySelectorAll('[data-thumb]').forEach(x => thumbs.observe(x))
  selected = new Set(chosen().map(x => x.path))
  if (anchor != null && anchor >= items.length) anchor = null
  update()
}

function update() {
  main.querySelectorAll('[data-i]').forEach(el => el.classList.toggle('sel', selected.has(items[el.dataset.i]
    .path)))
  measureFolder(one())
  showStatus()
  showTools()
  showDetails()
}

function showStatus() {
  const sel = chosen()
  const size = sel.length === 1 && measurable(sel[0]) ? '  ·  ' + sizeText(sel[0]) :
    sel.length && !sel.some(f => f.dir) ? '  ·  ' + bytes(sel.reduce((n, f) => n + f.size, 0)) : ''
  $('#status').textContent = 'Элементов: ' + items.length + (sel.length ? '　 Выбрано: ' + sel.length + size :
    '') + (data.limit ? '　 Показана часть результатов' : '') + (data.skipped ? '　 Пропущено: ' + data
    .skipped : '')
}

function showDetails(f = one()) {
  const pane = $('#details')
  pane.hidden = !details
  if (!details) return
  const many = selected.size > 1
  const path = f?.path ?? tab.path
  const pathRow = virtual(path) ? '' :
    `<dt class="path-label">${many ? 'Текущая папка' : 'Путь'}
      ${btn('copyPath', 'copy', 'Копировать путь', 'Копировать', '', 15)}
    </dt><dd id="detailPath"></dd>`
  const pairs = f ? [
    ['Тип', kind(f)],
    ['Размер', f.sizeError || sizeText(f)],
    ['Содержимое', f.stats && `Файлов: ${f.stats.files} · Папок: ${f.stats.folders}`],
    ['Неполный подсчёт', f.stats?.skipped && 'Пропущено: ' + f.stats.skipped],
    ['Дата изменения', date(f.modified)],
    ['Свободно', f.free && bytes(f.free)]
  ] : [
    ['Элементов', selected.size || items.length]
  ]
  pane.innerHTML = '<div class="bar">Сведения' + btn('details', 'close', 'Закрыть', '', '', 14) +
    '</div><div class="preview">' + (f ? fileIcon(f, 120) : glyph(many ? 'folder' : placeIcon(tab.path),
    106)) + '</div><h3>' + esc(f?.name || (many ? 'Выбрано: ' + selected.size : label(tab.path))) +
    '</h3><dl>' + pathRow + pairs.filter(x => x[1]).map(([k, v]) =>
      '<dt>' + k + '</dt><dd>' + esc(v) + '</dd>').join('') + '</dl>'
  if (pathRow) $('#detailPath').textContent = path
  if (f && ['image', 'text', 'code'].includes(f.icon)) {
    const box = pane.querySelector('.preview'),
      image = f.icon === 'image'
    request(image ? 'thumb' : 'text', {
      path: f.path,
      flag: true
    }).then(value => {
      if (value && box.isConnected) box.innerHTML = image ? '<img alt="" src="' + value + '">' : '<pre>' +
        esc(value) + '</pre>'
    }).catch(() => {})
  }
}
