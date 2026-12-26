const hasDevices = ['macos', 'linux'].includes(window.platform)
let usbDevices = [], deviceState = 'reading', scanningDevices = false

async function refreshDevices() {
  if (!hasDevices || !data || scanningDevices) return
  scanningDevices = true
  let next, state = ''
  try {
    next = await request('devices')
  } catch {
    next = usbDevices
    state = 'errDevices'
  } finally {
    scanningDevices = false
  }
  if (state === deviceState && JSON.stringify(next) === JSON.stringify(usbDevices)) return
  if (!state) {
    let detached = false
    for (const d of usbDevices.filter(old => !next.some(n => n.id === old.id))) {
      detached = true
      const root = phoneRoot(d)
      const inside = p => p === root || p.startsWith(root + '/')
      for (const key of phoneNames.keys()) if (inside(key)) phoneNames.delete(key)
      if (clip?.paths.some(inside)) clip = null
      for (const t of tabs) {
        t.back = t.back.filter(([p]) => !inside(p))
        t.forward = t.forward.filter(([p]) => !inside(p))
        if (inside(t.path)) {
          Object.assign(t, {path: '@devices', filter: '', deep: '', scroll: 0})
          if (t === tab) load()
        }
      }
    }
    if (detached) {
      showTabs()
      showNav()
      showTools()
    }
  }
  usbDevices = next
  deviceState = state
  if (data.path !== tab.path) return
  showSide()
  if (tab.path === '@devices') {
    anchor = null
    showFiles()
  }
}

if (hasDevices) {
  window.addEventListener('focus', refreshDevices)
  setInterval(() => {
    if (!document.hidden && (side || tab?.path === '@devices' || tabs.some(t => phonePath(t.path)))) refreshDevices()
  }, 3000)
}

function deviceRows() {
  return usbDevices.map(d => ({
    ...d, device: true, path: '@usb:' + d.id, icon: d.mobile ? 'phone' : 'usb',
    name: d.name || tr('usbDevice') + ' ' + d.product
  })).sort((a, b) => Number(b.mobile) - Number(a.mobile) || collator.compare(a.name, b.name))
}

function deviceLinks() {
  return deviceRows().map(d =>
    `<button class="sub ${tab.path.split('/')[0] === phoneRoot(d) ? 'on' : ''}" data-act="deviceOpen" data-device="${esc(d.path)}" aria-label="${esc(d.name)}">
      ${glyph(d.icon, 20)}<span class="clip">${esc(d.name)}</span>
    </button>`).join('')
}

function devicesPage(filter) {
  const rows = deviceRows().filter(d =>
    [d.name, d.vendor, d.product].some(text => text.toLowerCase().includes(filter)))
  const group = (title, devices) => devices.length ? `
    <h3>${tr(title)}</h3><div class="connection-list">${devices.map(d =>
      `<div class="connection" data-i="${items.push(d)-1}" title="${esc(d.name)}">
        <div>${glyph(d.icon, 40)}
          <span class="clip">${esc(d.name)}<small>${esc([d.vendor, 'USB'].filter(Boolean).join(' · '))}</small></span>
        </div>
        ${d.files ? btn('deviceOpen', 'folder', tr('phoneFiles'), '', `data-device="${esc(d.path)}"`) : ''}
        ${btn('deviceInfo', 'details', tr('details'), '', `data-device="${esc(d.path)}"`)}
      </div>`).join('')}</div>` : ''
  const message = deviceState || (filter ? 'noMatches' : 'noDevices')
  return `<div class="connections">
    <div class="bar">${glyph('devices', 36)}<h2>${tr('devices')}</h2></div>
    ${group('mobileDevices', rows.filter(d => d.mobile))}
    ${group('usbDevices', rows.filter(d => !d.mobile))}
    ${rows.length ? '' : `<div class="empty">${glyph('devices', 56)}
      <strong>${tr(message)}</strong>${message === 'noDevices' ? tr('deviceHint') : ''}</div>`}
  </div>`
}

function deviceInfo(path) {
  details = true
  const index = items.findIndex(d => d.path === path)
  if (tab.path !== '@devices' || index < 0) return load('@devices', '', 'go', [path])
  choose(index)
  main.querySelector('.sel')?.scrollIntoView({block: 'nearest'})
}

const phonePath = path => path?.startsWith('@phone:')
const phoneRoot = d => '@phone:' + d.id
const phoneNames = new Map()
const phoneTitle = path => {
  const row = phoneNames.get(path)
  return row?.nameKey ? tr(row.nameKey) : row?.name || path.split('/').pop()
}
const phoneDisplay = path => {
  let current = ''
  return path.split('/').map(part => phoneTitle(current += (current ? '/' : '') + part)).join('/')
}

function openDevice(d, extra = false) {
  if (!d.files) return deviceInfo(d.path)
  const root = phoneRoot(d)
  phoneNames.set(root, {name: d.name})
  return extra ? newTab(root) : go(root)
}

async function phoneList(path) {
  const [next, rows] = await Promise.all([
    request('list', {path: '@devices'}),
    request('phoneList', {path})
  ])
  next.path = path
  next.crumbs = [{path: '@devices'}]
  let current = ''
  for (const part of path.split('/')) {
    current += (current ? '/' : '') + part
    next.crumbs.push({path: current})
  }
  next.parent = next.crumbs.at(-2).path
  next.items = rows.filter(f => next.settings.hidden || !f.key.startsWith('.'))
  for (const f of next.items) {
    f.path = path + '/' + f.key
    if (f.dir && (f.nameKey || f.key !== f.name)) {
      phoneNames.set(f.path, {name: f.name, nameKey: f.nameKey})
    }
    if (f.localTime) f.modified = new Date(...f.localTime).getTime() / 1000
  }
  return next
}

async function openPhoneFile(f) {
  if (working) return toast(tr('wait'))
  working = true
  toast(tr('phoneLoading'), 0)
  try {
    if (window.platform === 'macos') {
      await request('phoneOpen', {path: f.path})
    } else {
      const image = f.icon === 'image'
      if (!image && !['text', 'code'].includes(f.icon)) throw Error(tr('phoneNoPreview'))
      const value = await request('phonePreview', {path: f.path, flag: image})
      if (value == null) throw Error(tr('phoneNoPreview'))
      dialog.innerHTML = `<form method="dialog" class="phone-preview">
        <h2 class="clip">${esc(f.name)}</h2>
        ${image ? `<img alt="" src="${value}">` : `<pre>${esc(value)}</pre>`}
        <div class="actions"><button>${tr('close')}</button></div></form>`
      dialog.onclose = null
      dialog.showModal()
    }
    toast('')
  } catch (e) {
    toast(e.message, 6000)
  } finally {
    working = false
  }
}
