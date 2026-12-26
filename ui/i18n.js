const languages = {ru: 'Русский', en: 'English', 'zh-CN': '简体中文'}
let language, dateFmt, collator

function tr(key, ...args) {
  const text = translations[language][key] ?? translations.ru[key] ?? key
  return args.length ? text.replace(/\{(\d+)\}/g, (_, i) => args[i]) : text
}

function errorMessage(code) {
  return code.startsWith('err') ? tr(code) : code
}

// Only the built-in places have translation keys. Never translate user filenames.
function localizePlaces() {
  if (phonePath(data.path)) {
    for (const f of data.items) if (f.nameKey) f.name = tr(f.nameKey)
  }
  for (const place of [...data.places, ...data.pins, ...data.drives]) {
    if (place.nameKey) place.name = tr(place.nameKey)
  }
}

function applyLanguage(code) {
  language = code
  document.documentElement.lang = code
  document.title = tr('appName')
  dateFmt = new Intl.DateTimeFormat(code, {
    day: '2-digit', month: '2-digit', year: 'numeric',
    hour: '2-digit', minute: '2-digit', hourCycle: 'h23'
  })
  collator = new Intl.Collator(code, {numeric: true, sensitivity: 'base'})
  address.setAttribute('aria-label', tr('address'))
  search.setAttribute('aria-label', tr('search'))
  search.placeholder = tr('search')
  sidebar.setAttribute('aria-label', tr('navigation'))
  sideToggle.setAttribute('aria-label', tr('collapseNav'))
  $('#plus').innerHTML = btn('newtab', 'plus', tr('newTab'), '', '', 16)
  window.showFullscreen(fullscreen)
}

async function changeLanguage(code) {
  if (code === language) return
  if (working) return toast(tr('wait'))
  await request('language', {name: code})
  applyLanguage(code)
  data.settings.language = code
  localizePlaces()
  toast('')
  search.placeholder = tr('searchIn', label(tab.path))
  showTabs()
  showNav()
  showSide()
  showFiles()
}
