const hasNetwork = window.platform === 'macos'
let discovering, nearby = [], discoveryError = '', networkBusy = false
let serverCount = 0

function networkDrive(path) {
  return data?.drives.find(d => d.network && (path === d.path || path?.startsWith(d.path + '/')))
}

function discoverServers() {
  if (discovering) return
  discoveryError = ''
  discovering = request('discover').then(servers => {
    nearby = servers
  }).catch(() => {
    nearby = []
    discoveryError = 'errDiscovery'
  }).finally(() => {
    discovering = null
    if (tab.path === '@network') showFiles()
  })
}

async function refreshDrives() {
  const snapshot = data
  const drives = await request('volumes')
  if (snapshot !== data) return
  data.drives = drives
  localizePlaces()
  showSide()
  if (tab.path === '@network' || tab.path === '@pc') showFiles()
}

if (hasNetwork) window.addEventListener('focus', () => {
  if (data && !networkBusy) refreshDrives()
})

function networkPage(filter) {
  const matches = text => text.toLowerCase().includes(filter)
  const drives = data.drives.filter(d => d.network && matches(d.name))
  const saved = data.settings.servers.filter(matches)
  const servers = nearby.filter(s => matches(s.name) || matches(s.address))
    .sort((a, b) => collator.compare(a.name, b.name))
  serverCount = saved.length + servers.length
  const server = (url, name, favorite) =>
    `<div class="connection">
      <button data-act="server" data-url="${esc(url)}" title="${esc(url)}">
        ${glyph(favorite ? 'stars' : 'pc', 34)}
        <span class="clip">${esc(name)}${name !== url ? `<small>${esc(url)}</small>` : ''}</span>
      </button>
      ${favorite ? btn('forgetServer', 'close', tr('forgetServer'), '', `data-url="${esc(url)}"`, 15) : ''}
    </div>`
  const group = (title, rows) => rows.length ?
    `<h3>${tr(title)}</h3><div class="connection-list">${rows.join('')}</div>` : ''
  const protocols = {smbfs: 'SMB', afpfs: 'AFP', webdav: 'WebDAV', nfs: 'NFS'}
  const connected = drives.map(d =>
    `<div class="connection" data-i="${items.push(d)-1}" title="${esc(d.path)}">
      <div>${glyph('drive', 34)}
        <span class="clip">${esc(d.name)}<small>${esc(protocols[d.filesystem] || d.filesystem)}</small></span>
      </div>
      ${btn('disconnect', 'eject', tr('disconnect'), '', `data-path="${esc(d.path)}"`)}
    </div>`)
  const message = discovering ? 'discovering' : discoveryError || (filter ? 'noMatches' : 'noServers')
  return `<div class="connections">
    <div class="bar">${glyph('network', 36)}<h2>${tr('network')}</h2>
      ${btn('connect', 'plus', tr('connectServer') + ' (⌘K)', tr('connectServer'))}
    </div>
    ${group('connectedDrives', connected)}
    ${group('savedServers', saved.map(url => server(url, url, true)))}
    ${group('nearby', servers.map(s => server(s.address, s.name, false))) ||
      `<h3>${tr('nearby')}</h3><div class="network-message">${tr(message)}</div>`}
  </div>`
}

function serverDialog(initial = '') {
  if (networkBusy || working) return toast(tr('wait'))
  toast('')
  dialog.innerHTML = `<form method="dialog" class="server-dialog">
    <h2>${tr('connectServer')}</h2>
    <label>${tr('serverAddress')}
      <input required autocomplete="off" spellcheck="false" placeholder="smb://server/share">
    </label>
    <p>${tr('serverHint')}</p>
    <label><input type="checkbox"> ${tr('saveServer')}</label>
    <div class="actions"><button type="button" value="cancel">${tr('cancel')}</button>
      <button value="connect" class="primary">${tr('connect')}</button></div>
  </form>`
  const input = dialog.querySelector('input')
  input.value = initial
  dialog.returnValue = ''
  dialog.onclose = () => {
    const value = input.value.trim()
    input.value = ''
    if (dialog.returnValue === 'connect' && value)
      connectServer(value, dialog.querySelector('input[type=checkbox]').checked)
  }
  dialog.querySelector('[value=cancel]').onclick = () => dialog.close('cancel')
  dialog.showModal()
  input.focus()
  input.select()
}

async function saveServer(path, flag) {
  const servers = await request('server', {path, flag})
  data.settings.servers = servers
  if (tab.path === '@network') showFiles()
}

async function connectServer(path, save = false) {
  if (networkBusy || working) return toast(tr('wait'))
  networkBusy = true
  const origin = tab
  const id = loadId
  toast(tr('connecting'), 0)
  try {
    const paths = await request('connect', {path})
    toast('')
    if (!paths) return
    if (save) await saveServer(path, true).catch(error => toast(error.message))
    await refreshDrives()
    if (origin === tab && id === loadId) {
      await load(paths.length === 1 ? paths[0] : '@network', '', 'go')
    }
    if (!paths.length) toast(tr('alreadyConnected'))
  } catch (error) {
    toast(error.message, 6000)
  } finally {
    networkBusy = false
  }
}

async function disconnectDrive(path) {
  if (working || networkBusy) return toast(tr('wait'))
  const drive = data.drives.find(d => d.network && d.path === path)
  if (!drive || !await ask(tr('disconnect'), tr('disconnect'), null, drive.name)) return
  networkBusy = true
  try {
    stopMeasuring()
    await request('disconnect', {path})
    const inside = p => p === path || p.startsWith(path + '/')
    for (const t of tabs) {
      t.back = t.back.filter(([p]) => !inside(p))
      t.forward = t.forward.filter(([p]) => !inside(p))
      if (inside(t.path)) Object.assign(t, {path: '@network', filter: '', deep: '', scroll: 0})
    }
    if (clip?.paths.some(inside)) clip = null
    await load()
  } finally {
    networkBusy = false
  }
}
