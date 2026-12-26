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
  if (!p) return
  if (error) p.fail(Object.assign(Error(errorMessage(error)), {code: error}))
  else p.ok(value)
}

function frame(name) {
  if (name === 'close' && working) return toast(tr('wait'))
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
  '@home': 'home',
  '@pc': 'pc',
  '@network': 'network',
  '@devices': 'devices',
  '@stars': 'favorites',
  '@gallery': 'gallery'
}
const virtual = path => !!titles[path]
const label = path => phonePath(path) ? phoneTitle(path) : virtual(path) ? tr(titles[path]) : data?.places.find(f => f.path == path)?.name || data?.drives.find(f => f
  .path == path)?.name || path?.split(/[\\/]/).filter(Boolean).pop() || path
const placeIcon = path => phonePath(path) ? (path.includes('/') ? 'folder' : 'phone') : virtual(path) ? path.slice(1) : data?.places.find(f => f.path == path)?.icon || data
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
  return n.toLocaleString(language, {
    maximumFractionDigits: i && n < 100 ? 1 : 0
  }) + ' ' + tr(['bytes', 'kb', 'mb', 'gb', 'tb'][i])
}
const date = n => n ? dateFmt.format(n * 1000).replace(',', '') : ''
const kind = f => f.link ? tr('link') : f.dir ? tr('folder') : f.ext ? tr('fileType', f.ext.toUpperCase()) : tr('file')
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
const normal = () => !phonePath(tab.path) && !virtual(tab.path) && !tab.deep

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
    `<div class="tab ${tab===t?'current':''}" data-tab="${i}" title="${esc(phonePath(t.path) ? phoneDisplay(t.path) : virtual(t.path) ? label(t.path) : t.path)}">${glyph(placeIcon(t.path),19)}<span class="clip">${esc(label(t.path))}</span>${btn('closeTab','close',tr('closeTab'),'','',13)}</div>`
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
    if (id === loadId) toast(tr('reading'), 0)
  }, 350)
  try {
    const next = phonePath(path) ? await phoneList(path) : await request('list', {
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
    localizePlaces()
    if (next.path === '@network') discoverServers()
    if (next.path === '@devices' || deviceState === 'reading') refreshDevices()
    const share = networkDrive(next.path)
    if (share) {
      data.crumbs = data.crumbs.slice(data.crumbs.findIndex(c => c.path === share.path))
      data.crumbs.unshift({path: '@network'})
      if (next.path === share.path) data.parent = '@network'
    }
    tab.path = next.path
    tab.deep = deep
    search.value = deep || tab.filter
    search.placeholder = tr('searchIn', label(tab.path))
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
    toast(e.message, phonePath(path) ? 7500 : 3000)
  } finally {
    clearTimeout(wait)
    if (id === loadId) main.inert = false
    if (id === loadId && $('#toast').textContent === tr('reading')) toast('')
  }
}

function historyGo(key) {
  const target = tab[key].at(-1)
  if (target) load(target[0], target[1], key)
}

function showNav() {
  $('#history').innerHTML = btn('back', 'back', tr('back'), '', tab.back.length ? '' : 'disabled') +
    btn('forward', 'forward', tr('forward'), '', tab.forward.length ? '' : 'disabled') +
    btn('up', 'up', tr('up'), '', tab.deep || !virtual(tab.path) ? '' : 'disabled') + btn(
      'refresh', 'refresh', tr('refreshTip'))
  const crumb = (p, text, ic = '') =>
    `<button data-go="${esc(p)}">${ic?glyph(ic,19):''}<span class="clip">${esc(text)}</span></button>`
  const arrow = icon('next', 13)
  const c = $('#crumbs')
  const root = phonePath(tab.path) ? '@devices' : networkDrive(tab.path) ? '@network' : '@pc'
  c.innerHTML = virtual(tab.path) ? crumb(tab.path, '', placeIcon(tab.path)) + arrow + crumb(tab.path, label(
      tab.path)) + arrow :
    crumb(root, '', placeIcon(root)) + arrow + data.crumbs.map(x => crumb(x.path, label(x.path) || x.name)).join(
    arrow) + arrow
  // Collapse whole path components instead of cutting through a folder name.
  if (!virtual(tab.path) && !address.hidden) return
  if (c.scrollWidth > c.clientWidth && data.crumbs.length) {
    const tail = data.crumbs.slice()
    do {
      tail.shift()
      c.innerHTML = btn('parents', 'more', tr('parents')) + arrow +
        tail.map(x => crumb(x.path, label(x.path) || x.name)).join(arrow) + arrow
    } while (c.scrollWidth > c.clientWidth && tail.length > 1)
  }
}

function editAddress() {
  $('#crumbs').hidden = true
  address.hidden = false
  address.value = virtual(tab.path) || phonePath(tab.path) ? data.home : tab.path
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
    const value = address.value
    address.blur()
    if (hasNetwork && /^(?:[a-z]+:\/\/|\\\\)/i.test(value.trim())) {
      address.value = ''
      connectServer(value)
    } else go(value)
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
  const label = expanded ? tr('collapseNav') : tr('expandNav')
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
    toast(tr('saveNavFailed', error.message)))
}

function showSide() {
  sidebarCollapsed ??= data.settings.sidebar_collapsed

  function link(f, sub = false, pin = false) {
    const group = f.path === '@pc' ? 'drives' : f.path === '@devices' && usbDevices.length ? 'devices' : ''
    const arrow = group ?
      `<span class="arrow" data-act="${group}">${icon(collapsed.has(group) ? 'next' : 'down', 12)}</span>` : ''
    return `<button data-go="${esc(f.path)}" class="${tab.path===f.path?'on ':''}${sub?'sub':''}" aria-label="${esc(f.name)}">${arrow}${glyph(f.icon,20)}<span class="clip">${esc(f.name)}</span>${pin?'<span class="pin">'+icon('pin',14)+'</span>':''}</button>`
  }
  $('#links').innerHTML = ['@home', '@gallery', '@stars'].map(p => link({
      path: p,
      name: label(p),
      icon: placeIcon(p)
    })).join('') +
    (data.pins.length ? '<hr>' + data.pins.map(p => link(p, false, true)).join('') : '') +
    '<hr>' + link({
      path: '@pc',
      name: label('@pc'),
      icon: 'pc'
    }) +
    (collapsed.has('drives') ? '' : data.drives.filter(d => !d.network).map(d => link(d, true)).join('')) +
    link({
      path: data.home,
      name: label(data.home),
      icon: 'user'
    }, true)
  if (hasDevices) {
    $('#links').insertAdjacentHTML('beforeend', '<hr>' +
      link({path: '@devices', name: tr('devices'), icon: 'devices'}) +
      (collapsed.has('devices') ? '' : deviceLinks()))
  }
  if (hasNetwork) {
    $('#links').insertAdjacentHTML('beforeend', '<hr>' +
      link({path: '@network', name: tr('network'), icon: 'network'}) +
      data.drives.filter(d => d.network).map(d => link(d, true)).join(''))
  }
  applySidebar()
}

function showTools() {
  const common = btn('more', 'more', tr('more')) + space +
    btn('details', 'details', tr('detailsTip'), tr('details'), details ? 'class="on"' : '') +
    sep + btn('settings', 'gear', tr('settings'), '', 'aria-haspopup="true"', 19)
  if (tab.path === '@network' || tab.path === '@devices') {
    $('#tools').innerHTML = btn('refresh', 'refresh', tr('refreshTip'), tr('refresh')) +
      (tab.path === '@devices' && one()?.files ? btn('open', 'folder', tr('phoneFiles'), tr('phoneFiles')) : '') +
      (tab.path === '@network' ?
        btn('disconnect', 'eject', tr('disconnect'), tr('disconnect'), one()?.network ? '' : 'disabled') : '') +
      sep + common
    $('#views').innerHTML = ''
    return
  }
  const oneFile = one(),
    active = selected.size && !chosen().some(protectedPath) ? '' : 'disabled'
  if (phonePath(tab.path)) {
    $('#tools').innerHTML = btn('open', 'open', tr('open'), tr('open'), oneFile ? '' : 'disabled') +
      btn('copy', 'copy', tr('copyTip'), tr('copy'), selected.size && chosen().every(f => !f.dir) ? '' : 'disabled') + sep +
      btn('sort', 'sort', tr('sort'), tr('sort')) + btn('view', 'list', tr('view'), tr('view')) + sep + common
  } else $('#tools').innerHTML = btn('new', 'new', tr('new'), tr('new'), normal() || tab.path === '@home' ? '' :
      'disabled') + sep +
    btn('cut', 'cut', tr('cutTip'), '', active) + btn('copy', 'copy', tr('copyTip'), '',
      active) +
    btn('paste', 'paste', tr('pasteTip'), '', clip && normal() ? '' : 'disabled') +
    btn('rename', 'rename', tr('renameTip'), '', oneFile && !protectedPath(oneFile) ? '' : 'disabled') +
    btn('star', 'star', tr('favorites'), '', oneFile ? data.settings.stars.includes(oneFile.path) ? 'class="on"' :
      '' : 'disabled') +
    btn('trash', 'trash', tr('trashTip'), '', active) + sep +
    btn('sort', 'sort', tr('sort'), tr('sort')) + btn('view', 'list', tr('view'), tr('view')) + sep + common
  $('#views').innerHTML = btn('list', 'list', tr('list'), '', tab.view == 'list' ? 'class="on"' : '', 16) +
    btn('grid', 'grid', tr('icons'), '', tab.view == 'grid' ? 'class="on"' : '', 16)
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

const measurable = f => f?.dir && !f.phone && !f.link && f.icon !== 'drive' && !data.drives.some(d => d.path === f.path)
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
  if (f.sizeError) return tr('unavailable')
  if (f.stats) return (f.stats.skipped ? '≥ ' : '') + bytes(f.size)
  return sizeTask?.file === f ? tr('calculating') : '—'
}

function sizeHint(f) {
  if (f.sizeError) return errorMessage(f.sizeError)
  if (!f.stats) return tr('measureHint')
  return tr('byteCount', f.size.toLocaleString(language)) +
    (f.stats.skipped ? ' · ' + tr('skipped', f.stats.skipped) : '')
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
      f.sizeError = error.code || error.message
    }
    sizeTask = null
    paintSize(f)
    showStatus()
    showDetails(f)
  }, 250)
}

function renderFile(f, tile = false) {
  const idx = items.push(f) - 1
  const attrs = `data-i="${idx}" title="${esc(f.phone ? phoneDisplay(f.path) : f.path)}"`
  const art = fileIcon(f, tile ? 90 : 24)
  const badge = f.videoFrame ? `<span class="frame-tag" aria-label="${esc(tr('firstFrame'))}">${tile ? esc(f.ext.toUpperCase()) : ''}</span>` : ''
  const pic = f.icon === 'image' || f.videoFrame ?
    `<span data-${f.phone ? 'phone-' : ''}thumb="${idx}">${art}${badge}</span>` : art
  const cut = clip?.cut && clip.paths.includes(f.path) ? ' cut' : ''
  if (tile)
  return `<div ${attrs} class="tile${cut}"><div class="art">${pic}</div><span>${esc(f.name)}</span></div>`
  const info = virtual(tab.path) || tab.deep ? label(f.parent) : kind(f)
  const hint = measurable(f) ? `title="${esc(sizeHint(f))}"` : ''
  return `<div ${attrs} class="row${cut}"><div class="name">${pic}<span class="clip">${esc(f.name)}</span>${f.link?icon('link',14):''}</div><div class="clip">${esc(info)}</div><div class="clip">${date(f.modified)}</div><div class="clip file-size" ${hint}>${sizeText(f)}</div></div>`
}
const columns = () => ({
  name: tr('name'),
  [virtual(tab.path) || tab.deep ? 'parent' : 'type']: virtual(tab.path) || tab.deep ? tr('location') :
    tr('type'),
  modified: tr('modified'),
  size: tr('size')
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
  const empty = tab.filter || tab.deep ? tr('noMatches') : ({
    '@home': tr('noRecent'),
    '@stars': tr('noFavorites'),
    '@gallery': tr('noPhotos')
  })[tab.path] || (phonePath(tab.path) && tab.path.split('/').length === 2 && tab.path.endsWith('/apps') ? tr('noSharedApps') : tr('empty'))
  const help = tab.path === '@stars' ? tr('favoritesHelp') : tab.path ===
    '@gallery' ? tr('galleryHelp') : ''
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
  resetPhoneThumbs()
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
  if (tab.path === '@network') {
    html = networkPage(filter)
  } else if (tab.path === '@devices') {
    html = devicesPage(filter)
  } else if (tab.path === '@home' && !tab.deep && !filter) {
    if (data.pins.length) html += section('quickAccess', tr('quickAccess'), () => '<div class="tiles quick">' +
      data.pins.map(f => renderFile(f, true)).join('') + '</div>')
    html += section('recent', tr('recent'), () => listing(files))
  } else if (tab.path === '@pc' && !tab.deep && !filter) {
    html = section('volumes', tr('volumes'), () => '<div class="drives">' + data.drives.map(f =>
      `<div class="drive" data-i="${items.push(f)-1}">${glyph('drive',54)}<div>${esc(f.name)}${f.total?`<div class="meter"><i style="width:${100-100*f.free/f.total}%"></i></div><small>${tr('freeOf', bytes(f.free), bytes(f.total))}</small>`:''}</div></div>`
      ).join('') + '</div>')
    html += section('places', tr('folders'), () => '<div class="tiles quick">' + data.places.map(f => renderFile(f,
      true)).join('') + '</div>')
  } else {
    if (tab.deep) html += '<div class="bar">' + tr('searchResults') + ' ' + btn('cancelSearch', 'close',
      tr('closeSearch')) + '</div>'
    else if (virtual(tab.path) && !filter) html += '<div class="sectionTitle">' + esc(label(tab.path)) +
      '</div>'
    html += listing(files)
  }
  $('#files').innerHTML = html
  document.querySelectorAll('[data-thumb]').forEach(x => thumbs.observe(x))
  document.querySelectorAll('[data-phone-thumb]').forEach(x => phoneThumbs.observe(x))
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

const itemCount = () => items.length + (tab.path === '@network' ? serverCount : 0)

function showStatus() {
  const sel = chosen()
  const size = sel.length === 1 && measurable(sel[0]) ? '  ·  ' + sizeText(sel[0]) :
    sel.length && !sel.some(f => f.dir || f.device) ? '  ·  ' + bytes(sel.reduce((n, f) => n + f.size, 0)) : ''
  $('#status').textContent = [
    tr('itemCount', itemCount()),
    phonePath(tab.path) && tr('phoneReadOnly'),
    sel.length && tr('selected', sel.length) + size,
    data.limit && tr('limited'),
    data.skipped && tr('skipped', data.skipped)
  ].filter(Boolean).join('\u2003')
}

let pendingPhoneDetails
function showDetails(f = one()) {
  const pane = $('#details')
  pane.hidden = !details
  if (!details) {
    pane.replaceChildren()
    return
  }
  const many = selected.size > 1
  const path = f?.path ?? tab.path
  const pathRow = virtual(path) || phonePath(path) || f?.device ? '' :
    `<dt class="path-label">${many ? tr('currentFolder') : tr('path')}
      ${btn('copyPath', 'copy', tr('copyPath'), tr('copy'), '', 15)}
    </dt><dd id="detailPath"></dd>`
  const pairs = f?.device ? [
    [tr('type'), tr(f.mobile ? 'mobileDevice' : 'usbDevice')],
    [tr('manufacturer'), f.vendor],
    [tr('connection'), 'USB'],
    ['VID:PID', f.product]
  ] : f ? [
    [tr('type'), kind(f)],
    [tr('size'), f.sizeError ? errorMessage(f.sizeError) : sizeText(f)],
    [tr('contents'), f.stats && tr('counts', f.stats.files, f.stats.folders)],
    [tr('partial'), f.stats?.skipped && tr('skipped', f.stats.skipped)],
    [tr('modified'), date(f.modified)],
    [tr('free'), f.free && bytes(f.free)]
  ] : [
    [tr('items'), selected.size || itemCount()]
  ]
  pane.innerHTML = '<div class="bar">' + tr('details') + btn('details', 'close', tr('close'), '', '', 14) +
    '</div><div class="preview">' + (f ? fileIcon(f, 120) : glyph(many ? 'folder' : placeIcon(tab.path),
    106)) + '</div><h3>' + esc(f?.name || (many ? tr('selected', selected.size) : label(tab.path))) +
    '</h3><dl>' + pathRow + pairs.filter(x => x[1]).map(([k, v]) =>
      '<dt>' + k + '</dt><dd>' + esc(v) + '</dd>').join('') + '</dl>'
  if (pathRow) $('#detailPath').textContent = path
  if (f && (f.videoFrame || ['image', 'text', 'code'].includes(f.icon))) {
    const box = pane.querySelector('.preview'),
      image = f.icon === 'image' || f.videoFrame
    const preview = async () => {
      if (!box.isConnected) return
      let value
      if (f.phone) {
        // After a slow transfer only the latest selection still has a live pane.
        if (pendingPhoneDetails) await pendingPhoneDetails.catch(() => {})
        if (!box.isConnected || working) return
        pendingPhoneDetails = image ? phoneImage(f) : request('phonePreview', {path: f.path})
        try {
          value = await pendingPhoneDetails
        } finally {
          pendingPhoneDetails = null
        }
      } else {
        value = await request(image ? 'thumb' : 'text', {path: f.path, flag: true})
      }
      if (value && box.isConnected) box.innerHTML = image ? '<img alt="" src="' + value + '">' : '<pre>' +
        esc(value) + '</pre>'
    }
    // Avoid queuing transfers while moving the selection with the arrow keys.
    if (f.phone) setTimeout(() => {
      if (!working) preview().catch(() => {
        if (f.videoFrame && box.isConnected) box.textContent = tr('phoneNoFrame')
      })
    }, 250)
    else preview().catch(() => {})
  }
}
