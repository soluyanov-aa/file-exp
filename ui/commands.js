const desktopActions = ['macos', 'linux'].includes(window.platform)
const option = (id, ic, title, key = '', enabled = true) =>
  `<button data-act="${id}" ${enabled?'':'disabled'}>${icon(ic,17)}${esc(title)}<small>${esc(key)}</small></button>`
const checked = (id, title, yes) => option(id, yes ? 'check' : '', title)

function popup(e, rows, context = false) {
  const rect = e?.target?.closest('button')?.getBoundingClientRect()
  menu.innerHTML = rows.filter(Boolean).join('')
  menu.hidden = false
  const left = context ? e.clientX : rect?.left ?? 15,
    top = context ? e.clientY : rect?.bottom ?? 152
  menu.style.left = Math.max(4, Math.min(left, innerWidth - menu.offsetWidth - 6)) + 'px'
  menu.style.top = Math.max(4, Math.min(top + 3, innerHeight - menu.offsetHeight - 6)) + 'px'
}

function ask(title, action, value, body = '') {
  return new Promise(resolve => {
    dialog.innerHTML = '<form method="dialog"><h2>' + esc(title) + '</h2>' + esc(body) + (value === null ?
        '' : '<input required autocomplete="off" spellcheck="false" aria-label="' + tr('name') + '">') +
      '<div class="actions"><button type="button" id="cancel">' + tr('cancel') + '</button><button class="primary" value="ok">' +
      esc(action) + '</button></div></form>'
    dialog.returnValue = ''
    dialog.showModal()
    const input = dialog.querySelector('input')
    if (input) {
      input.value = value;
      input.focus()
      input.setSelectionRange(0, value.lastIndexOf('.') > 0 ? value.lastIndexOf('.') : value.length)
    }
    $('#cancel').onclick = () => dialog.close('cancel')
    dialog.onclose = () => resolve(dialog.returnValue === 'ok' ? input?.value ?? true : null)
  })
}

function protectedPath(f) {
  return phonePath(f?.path) || f?.path?.startsWith('@usb:') || f?.icon === 'drive' || f?.path === data.home || data.places.some(x => x.path === f?.path) ||
    data.drives.some(x => x.path === f?.path) || tab.path === '@home' && data.settings.pins.includes(f?.path)
}
async function mutate(op, args, success = '') {
  if (working) return toast(tr('wait'))
  working = true
  let select = []
  try {
    if (op === 'paste' || op === 'phoneCopy') toast(tr('processing'), 0)
    select = await request(op, args)
    if (op === 'paste' && args.flag) clip = null
    if (op === 'new' && tab.path === '@home') await load(args.path, '', 'go', select)
    else await load(tab.path, tab.deep, 'refresh', select)
    if (success) toast(success)
  } catch (err) {
    await load()
    toast(err.message, 5000)
  } finally {
    working = false
  }
}

async function openFile(f, app = '') {
  await request(app ? 'openWith' : 'open', { path: f.path, name: app })
  if (tab.path === '@home' && !tab.deep) load()
}

async function openWith(f) {
  if (window.platform === 'linux') {
    const app = await request('chooseApplication', { path: f.path })
    if (app) await openFile(f, app)
    return
  }
  dialog.innerHTML = `<form method="dialog">
    <h2>${tr('openWithTitle')}</h2>
    <div class="clip" title="${esc(f.path)}">${esc(f.name)}</div>
    <div class="apps">${tr('findingApps')}</div>
    <div class="actions"><button value="other">${tr('otherApp')}</button>
      <button value="cancel" autofocus>${tr('cancel')}</button></div></form>`
  const list = dialog.querySelector('.apps')
  dialog.returnValue = ''
  dialog.showModal()
  let apps = []
  dialog.onclose = async () => {
    const choice = dialog.returnValue
    const app = choice === 'other' ? await request('chooseApplication') : apps[choice]?.path
    if (app) await openFile(f, app)
  }
  try {
    apps = await request('applications', { path: f.path })
    if (!list.isConnected || !dialog.open) return
    list.innerHTML = apps.map((app, index) =>
      `<button value="${index}" title="${esc(app.path)}">
        ${app.icon ? `<img width="24" height="24" alt="" src="data:image/tiff;base64,${app.icon}">` : icon('application', 24)}
        <span class="clip">${esc(app.name)}</span>${app.isDefault ? '<small>' + tr('defaultApp') + '</small>' : ''}
      </button>`).join('') || tr('chooseManually')
    list.querySelector('button')?.focus()
  } catch (error) {
    list.textContent = error.message
  }
}

function openItem(f, extra = false) {
  if (!f) return
  if (f.device) return openDevice(f, extra)
  if (f.phone && !f.dir) return openPhoneFile(f)
  if (f.dir) return extra ? newTab(f.path) : go(f.path)
  return openFile(f)
}

function choose(index, shift = false, toggle = false) {
  if (!items[index]) return
  if (!toggle) selected.clear()
  if (shift && anchor != null) {
    for (let i = Math.min(anchor, index); i <= Math.max(anchor, index); i++) selected.add(items[i].path)
  } else {
    const p = items[index].path
    if (toggle && selected.has(p)) selected.delete(p)
    else selected.add(p)
    anchor = index
  }
  update()
}
let menuFile = null

function context(e, f) {
  if (f?.phone || f?.device) {
    return popup(e, [
      selected.size === 1 && (f.phone || f.files) && option('open', 'open', f.device ? tr('phoneFiles') : tr('open'), 'Enter'),
      selected.size === 1 && f.dir && option('openTab', 'plus', tr('openTab')),
      f.phone && chosen().every(item => !item.dir) && option('copy', 'copy', tr('copy'), 'Ctrl+C'),
      option('details', 'details', details ? tr('hideDetails') : tr('showDetails'), 'Alt+P'),
      option('refresh', 'refresh', tr('refresh'), 'F5')], true)
  }
  menuFile = f
  const has = !!f,
    only = selected.size <= 1,
    canEdit = has && !protectedPath(f) && !chosen().some(protectedPath)
  const pin = f?.dir && data.settings.pins.includes(f.path)
  const star = has && data.settings.stars.includes(f.path)
  popup(e, [
    hasNetwork && !has && tab.path === '@network' && option('connect', 'link', tr('connectServer'), '⌘K'),
    has && only && option('open', 'open', tr('open'), 'Enter'),
    desktopActions && has && !f.dir && only &&
      option('openWith', 'application', tr('openWith')),
    f?.dir && only && option('openTab', 'plus', tr('openTab')),
    desktopActions && only && (has ? f.dir : normal()) &&
      option('terminal', 'terminal', tr('terminal')),
    only && data.drives.some(d => d.network && d.path === f?.path) &&
      option('disconnect', 'eject', tr('disconnect')),
    measurable(f) && only && option('folderSize', 'details', tr('folderSize')),
    has && only && f.parent && option('location', 'folder', tr('openLocation')),
    has && '<hr>',
    canEdit && option('cut', 'cut', tr('cut'), 'Ctrl+X'),
    canEdit && option('copy', 'copy', tr('copy'), 'Ctrl+C'),
    !has && normal() && option('paste', 'paste', tr('paste'), 'Ctrl+V', !!clip),
    canEdit && only && option('rename', 'rename', tr('rename'), 'F2'),
    !has && normal() && option('folder', 'folder', tr('createFolder'), 'Ctrl+Shift+N'),
    !has && normal() && option('file', 'file', tr('createFile')),
    !has && option('refresh', 'refresh', tr('refresh'), 'F5'),
    has && only && f.dir && option('pin', 'pin', pin ? tr('unpinQuick') :
      tr('pinQuick')),
    has && only && option('star', 'star', star ? tr('removeFavorite') : tr('addFavorite')),
    canEdit && '<hr>', canEdit && option('trash', 'trash', tr('trash'), 'Del'),
    option('details', 'details', details ? tr('hideDetails') : tr('showDetails'), 'Alt+P')
  ], true)
}

function changeSort(key) {
  tab.desc = tab.sort === key ? !tab.desc : key === 'modified'
  tab.sort = key
  showFiles()
}
async function action(a, e) {
  const f = menuFile || one()
  const paths = menuFile ? [menuFile.path] : [...selected]
  menuFile = null
  if (a === 'newtab') return newTab()
  if (a === 'closeTab') return closeTab(e ? tabs[e.target.closest('.tab').dataset.tab] : tab)
  if (['min', 'max', 'close'].includes(a)) return frame(a)
  if (!data) return
  const settings = data.settings
  const phoneCopy = a === 'copy' && phonePath(tab.path) && paths.length &&
    chosen().length === paths.length && chosen().every(item => item.phone && !item.dir)
  if (!phoneCopy && ['cut', 'copy', 'rename', 'trash'].includes(a) && (!paths.length || paths.some(p => protectedPath({
      path: p
    })))) return
  switch (a) {
    case 'parents':
      return popup(e, data.crumbs.map(x => '<button data-go="' + esc(x.path) + '">' + glyph(placeIcon(x
        .path), 18) + '<span class="clip">' + esc(label(x.path)) + '</span></button>'))
    case 'back':
    case 'forward':
      return historyGo(a)
    case 'up':
      return go(tab.deep ? tab.path : data.parent || '@pc')
    case 'refresh':
      return load(tab.path, tab.deep, 'refresh', [...selected])
    case 'open':
      return openItem(f)
    case 'deviceOpen': {
      const d = deviceRows().find(d => d.path === e.target.closest('[data-device]').dataset.device)
      if (d) return openDevice(d, e.metaKey || e.ctrlKey)
      return
    }
    case 'deviceInfo':
      return deviceInfo(e.target.closest('[data-device]').dataset.device)
    case 'connect':
      return serverDialog()
    case 'server':
      return serverDialog(e.target.closest('[data-url]').dataset.url)
    case 'forgetServer':
      return saveServer(e.target.closest('[data-url]').dataset.url, false)
    case 'disconnect':
      return disconnectDrive(e?.target.closest('[data-path]')?.dataset.path ?? f?.path)
    case 'openWith':
      return openWith(f)
    case 'terminal':
      return request('terminal', { path: f?.path ?? tab.path })
    case 'copyPath': {
      const path = $('#detailPath').textContent
      try {
        if (desktopActions) await request('copyPath', { path })
        else await navigator.clipboard.writeText(path)
        toast(tr('pathCopied'))
      } catch {
        toast(tr('copyFailed'))
      }
      break
    }
    case 'openTab':
      return openItem(f, true)
    case 'location':
      return load(f.parent, '', 'go', [f.path])
    case 'folderSize':
      details = true
      measureFolder(f)
      showDetails(f)
      showTools()
      break
    case 'details':
      details = !details;
      if (!details && !one()) stopMeasuring()
      showDetails();
      showTools();
      break
    case 'devices':
    case 'drives':
    case 'quickAccess':
    case 'recent':
    case 'volumes':
    case 'places':
      collapsed.has(a) ? collapsed.delete(a) : collapsed.add(a)
      showSide();
      showFiles();
      break
    case 'new':
      return popup(e, [option('folder', 'folder', tr('folderOption'), 'Ctrl+Shift+N'), option('file', 'file',
        tr('textDocument'))])
    case 'folder':
    case 'file': {
      if (!normal() && tab.path !== '@home') return
      const folder = a === 'folder'
      const path = tab.path === '@home' ? data.home : tab.path
      const name = await ask(folder ? tr('newFolder') : tr('newFile'), tr('create'), folder ? tr('newFolder') :
        tr('newFile') + '.txt', tab.path === '@home' ? path : '')
      if (name) return mutate('new', {
        path,
        name,
        flag: folder
      })
      break
    }
    case 'rename': {
      if (!f) return
      const name = await ask(tr('rename'), tr('save'), f.name)
      if (name && name !== f.name) return mutate('rename', {
        path: f.path,
        name
      })
      break
    }
    case 'trash': {
      const msg = paths.length === 1 ? tr('quotedName', label(paths[0])) : tr('selectedCount', paths.length)
      if (await ask(tr('trashConfirm'), tr('trash'), null, msg)) return mutate('trash', {
        paths
      }, tr('trashed'))
      break
    }
    case 'copy':
    case 'cut':
      clip = {
        paths,
        phone: phoneCopy,
        cut: a === 'cut'
      }
      showFiles();
      toast(tr(clip.cut ? 'readyToMove' : 'copied', paths.length));
      break
    case 'paste':
      if (clip && normal()) return mutate(clip.phone ? 'phoneCopy' : 'paste', {
        paths: clip.paths,
        path: tab.path,
        flag: clip.cut
      }, tr('done'))
      break
    case 'pin':
    case 'star': {
      if (!f || f.phone || f.device) return
      const flag = !settings[a + 's'].includes(f.path)
      return mutate(a, {
        path: f.path,
        flag
      }, a === 'pin' ? (flag ? tr('pinned') : tr('unpinned')) : (flag ?
        tr('added') : tr('removed')))
    }
    case 'sort':
      return popup(e, [...Object.entries(columns()).map(([k, v]) => checked('sort-' + k, v, k === tab
        .sort)), '<hr>', checked('asc', tr('ascending'), !tab.desc), checked('desc', tr('descending'), tab
          .desc)
      ])
    case 'asc':
    case 'desc':
      tab.sort ||= 'name';
      tab.desc = a === 'desc';
      showFiles();
      break
    case 'view':
      return popup(e, [checked('list', tr('list'), tab.view === 'list'), checked('grid', tr('largeIcons'),
        tab.view === 'grid'), '<hr>', checked('compact', tr('compact'), settings.compact), checked(
        'side', tr('navigation'), side), checked('details', tr('detailsPane'), details), checked(
        'hidden', tr('hidden'), settings.hidden)])
    case 'more':
      return popup(e, [option('all', 'check', tr('selectAll'), 'Ctrl+A'), option('invert', 'list',
        tr('invert')), option('pin', 'pin', settings.pins.includes(f?.path) ?
        tr('unpin') : tr('pin'), '', !!f?.dir && !f.phone), hasNetwork && '<hr>',
        hasNetwork && option('connect', 'link', tr('connectServer'), '⌘K')])
    case 'settings':
      return popup(e, [checked('dark', tr('dark'), settings.dark), checked('hidden', tr('hidden'),
        settings.hidden), checked('compact', tr('compact'), settings.compact), checked('side',
        tr('navigation'), side), '<hr>', '<div class="menu-label">' + tr('language') + '</div>',
        ...Object.entries(languages).map(([code, name]) =>
          checked('language-' + code, name, code === language))])
    case 'dark':
    case 'hidden':
    case 'compact':
      return mutate(a, {
        flag: !settings[a]
      })
    case 'side':
      side = !side;
      applySidebar()
      break
    case 'sidebar':
      return toggleSidebar()
    case 'grid':
    case 'list':
      tab.view = a;
      showFiles();
      break
    case 'all':
    case 'invert':
      selected = new Set(items.filter(f => (tab.path !== '@home' || !f.dir) && (a === 'all' || !selected
        .has(f.path))).map(f => f.path));
      update();
      break
    case 'cancelSearch':
      search.value = '';
      tab.filter = '';
      go(tab.path);
      break
    default:
      if (a.startsWith('language-')) return changeLanguage(a.slice(9))
      if (a.startsWith('sort-')) changeSort(a.slice(5))
  }
}
document.oncontextmenu = e => {
  if (e.target.closest('input')) return
  e.preventDefault()
  if (!data || dialog.open) return
  const el = e.target.closest('[data-i]')
  const link = e.target.closest('aside [data-go]')?.dataset.go
  if (link && !virtual(link)) {
    selected.clear();
    update()
    context(e, {
      path: link,
      name: label(link),
      dir: true,
      icon: placeIcon(link)
    })
  } else if (main.contains(e.target)) {
    if (el) {
      const idx = +el.dataset.i
      if (!selected.has(items[idx].path)) choose(idx)
      context(e, items[idx])
      if (selected.size > 1) menuFile = null
    } else {
      selected.clear();
      update();
      context(e, null)
    }
  }
}
document.onmousedown = e => {
  if (!menu.contains(e.target)) {
    menu.hidden = true;
    menuFile = null
  }
  if (e.button === 0 && e.target.closest('header') && !e.target.closest('button,.tab')) frame(e.detail ===
    2 ? 'max' : 'drag')
  if (e.button === 1) {
    const t = e.target.closest('.tab'),
      p = e.target.closest('[data-go]'),
      row = e.target.closest('[data-i]')
    if (t) closeTab(tabs[t.dataset.tab])
    else if (p) newTab(p.dataset.go)
    else if (row && items[row.dataset.i].device && items[row.dataset.i].files) openDevice(items[row.dataset.i], true)
    else if (row && items[row.dataset.i].dir) newTab(items[row.dataset.i].path)
    e.preventDefault()
  }
}
document.onclick = e => {
  menu.hidden = true
  const t = e.target.closest('.tab'),
    a = e.target.closest('[data-act]'),
    p = e.target.closest('[data-go]'),
    row = e.target.closest('[data-i]'),
    sort = e.target.closest('[data-sort]')
  if (a) return action(a.dataset.act, e)
  if (t) return switchTab(tabs[t.dataset.tab])
  if (!data) return
  if (p) return e.metaKey || e.ctrlKey ? newTab(p.dataset.go) : go(p.dataset.go)
  if (sort) return changeSort(sort.dataset.sort)
  if (row) return choose(+row.dataset.i, e.shiftKey, e.ctrlKey || e.metaKey)
  if (main.contains(e.target)) {
    selected.clear();
    update()
  }
}
main.ondblclick = e => {
  const row = e.target.closest('[data-i]')
  if (row && !e.target.closest('button')) openItem(items[row.dataset.i])
}
search.oninput = () => {
  if (!data) return
  if (tab.deep && !search.value) return action('cancelSearch')
  tab.filter = search.value
  selected.clear();
  anchor = null
  showFiles()
  main.scrollTop = 0
}
search.onkeydown = e => {
  if (e.key === 'Enter') {
    if (!phonePath(tab.path) && tab.path !== '@network' && tab.path !== '@devices') load(tab.path, search.value.trim(), 'go')
    search.blur()
  }
  if (e.key === 'Escape') {
    action('cancelSearch');
    search.blur()
  }
}
document.onkeydown = e => {
  if (dialog.open) return
  if (!menu.hidden && e.key === 'Escape') {
    menu.hidden = true;
    menuFile = null;
    return
  }
  const cmd = e.metaKey || e.ctrlKey
  if (e.code === 'F11' || (e.ctrlKey && e.metaKey && e.code === 'KeyF')) {
    e.preventDefault()
    if (!e.repeat) frame('max')
    return
  }
  if (e.key === 'Escape' && fullscreen && !e.defaultPrevented && !e.target.closest('input')) {
    e.preventDefault()
    return frame('exitFullscreen')
  }
  if (e.metaKey && e.code === 'KeyQ') {
    e.preventDefault();
    return frame('close')
  }
  if (!data) return
  if (hasNetwork && cmd && e.code === 'KeyK') {
    e.preventDefault()
    menu.hidden = true
    menuFile = null
    if (!e.repeat) return e.shiftKey ? go('@network') : serverDialog()
    return
  }
  if (cmd && e.code === 'KeyB' && !e.shiftKey && !e.altKey) {
    e.preventDefault()
    menu.hidden = true
    menuFile = null
    if (!e.repeat) toggleSidebar()
    return
  }
  if (cmd && e.code === 'KeyL') {
    e.preventDefault();
    return editAddress()
  }
  if (cmd && e.code === 'KeyF') {
    e.preventDefault();
    search.focus();
    search.select();
    return
  }
  if (e.target.closest('input')) return
  if (e.key === 'Enter' && e.target.closest('button')) return
  const shortcut = cmd ? ({
      KeyA: 'all',
      KeyC: 'copy',
      KeyX: 'cut',
      KeyV: 'paste',
      KeyT: 'newtab',
      KeyW: 'closeTab',
      KeyR: 'refresh',
      KeyN: e.shiftKey ? 'folder' : null,
      Backspace: 'trash'
    })[e.code] :
    e.altKey ? ({
      ArrowLeft: 'back',
      ArrowRight: 'forward',
      ArrowUp: 'up',
      KeyP: 'details'
    })[e.code] :
    ({
      F2: 'rename',
      F5: 'refresh',
      Enter: 'open',
      Delete: 'trash',
      Backspace: 'up'
    })[e.code]
  if (shortcut) {
    e.preventDefault();
    return action(shortcut)
  }
  if (cmd && e.code === 'Tab') {
    e.preventDefault();
    return switchTab(tabs[(tabs.indexOf(tab) + (e.shiftKey ? -1 : 1) + tabs.length) % tabs.length])
  }
  if (e.key === 'Escape') {
    selected.clear();
    update();
    if (tab.deep || tab.filter) action('cancelSearch')
  }
  if (e.key.startsWith('Arrow') && items.length) {
    e.preventDefault()
    let idx = items.findIndex(f => selected.has(f.path))
    if (idx < 0) idx = 0
    else {
      const el = main.querySelector('[data-i="' + idx + '"]')
      const cols = el.closest('.tiles') ? getComputedStyle(el.parentElement).gridTemplateColumns.split(' ')
        .length : 1
      idx = Math.max(0, Math.min(items.length - 1, idx + ({
        ArrowUp: -cols,
        ArrowDown: cols,
        ArrowLeft: -1,
        ArrowRight: 1
      })[e.key]))
    }
    choose(idx, e.shiftKey)
    main.querySelector('[data-i="' + idx + '"]').scrollIntoView({
      block: 'nearest'
    })
  }
}
let fullscreen = false
window.showFullscreen = active => {
  fullscreen = active
  if (!window.customFrame) return
  $('#frame').innerHTML = btn('min', 'min', tr('minimize'), '', '', 15) +
    btn('max', active ? 'restore' : 'max', active ? tr('exitFullscreen') : tr('fullscreen'), '', '', 14) +
    btn('close', 'close', tr('close'), '', '', 16)
}
applyLanguage(window.initialLanguage)
$('#searchBox').insertAdjacentHTML('beforeend', icon('search', 17))
newTab(window.startPath || '@home')
