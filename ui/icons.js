const $ = s => document.querySelector(s)
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;'
} [c]))
const strokes = {
  eject: 'M3 15 12 4l9 11ZM4 20h16',
  back: 'M20 12H4m7-7-7 7 7 7',
  forward: 'M4 12h16m-7-7 7 7-7 7',
  up: 'M12 20V4m-7 7 7-7 7 7',
  refresh: 'M20.3 10A8.4 8.4 0 1 0 19 17M20.3 4v6h-6',
  next: 'M9 5l7 7-7 7',
  down: 'M5 9l7 7 7-7',
  plus: 'M4 12h16M12 4v16',
  close: 'M5 5l14 14M19 5 5 19',
  max: 'M4 4h16v16H4z',
  restore: 'M3 8h13v13H3zM8 8V3h13v13h-5',
  min: 'M4 12h16',
  search: 'M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 1 1 15 0ZM16 16l5 5',
  new: 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0ZM7 12h10M12 7v10',
  cut: 'M10 17.5a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0Zm11 0a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0ZM8.5 14.5 18 2M15.5 14.5 6 2',
  copy: 'M9 4q0-2 2-2h8q2 0 2 2v11q0 2-2 2h-8q-2 0-2-2ZM5 7q-2 0-2 2v9q0 4 4 4h8',
  paste: 'M8 5H5q-2 0-2 2v13q0 2 2 2h10q2 0 2-2V7q0-2-2-2h-2M7 3q0-1 1-1h5q1 0 1 1v3H7ZM8 11h5m-5 4h5',
  rename: 'M8 6H4q-2 0-2 2v8q0 2 2 2h4M16 6h4q2 0 2 2v8q0 2-2 2h-4M12 2v20M9 2h6M9 22h6M5 12h3m8 0h3',
  trash: 'M3 6h18M9 5V2h6v3m-10 1 1.2 14q.2 2 2 2h7.6q1.8 0 2-2L19 6M10 10v8m4-8v8',
  sort: 'M7 21V3l-4 4m4-4 4 4m6-4v18l-4-4m4 4 4-4',
  list: 'M3 5h1m4 0h13M3 12h1m4 0h13M3 19h1m4 0h13',
  grid: 'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
  more: 'M4 12h.2M12 12h.2M20 12h.2',
  details: 'M2 5q0-2 2-2h16q2 0 2 2v14q0 2-2 2H4q-2 0-2-2ZM14 3v18m3-14h2m-2 4h2',
  fold: 'M2 5q0-2 2-2h16q2 0 2 2v14q0 2-2 2H4q-2 0-2-2ZM9 3v18m8-13-4 4 4 4',
  unfold: 'M2 5q0-2 2-2h16q2 0 2 2v14q0 2-2 2H4q-2 0-2-2ZM9 3v18m5-13 4 4-4 4',
  pin: 'M14 3l7 7m-2-1-5 5-.5 5.5-9-9 5.5-.5 5-5M9 15l-6 6',
  check: 'M4 12l5 5L20 6',
  link: 'M10 6l2-2a6 6 0 0 1 8 8l-3 3a5 5 0 0 1-7 0M14 18l-2 2a6 6 0 0 1-8-8l3-3a5 5 0 0 1 7 0',
  gear: 'M10 2h4l.7 2.6 2 .9 2.5-1.1 2.1 3.5-1.9 1.9v4.4l1.9 1.9-2.1 3.5-2.5-1.1-2 .9L14 22h-4l-.7-2.6-2-.9-2.5 1.1-2.1-3.5 1.9-1.9V9.8L2.7 7.9l2.1-3.5 2.5 1.1 2-.9ZM16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0Z',
  folder: 'M2 6q0-2 2-2h5l3 3h8q2 0 2 2v9q0 2-2 2H4q-2 0-2-2ZM2 10h20',
  file: 'M5 2h9l5 5v15H5ZM14 2v6h5M8 12h8m-8 4h7',
  star: 'm12 2 3 6.4 7 1-5 5 1 7-6-3.3-6 3.3 1-7-5-5 7-1Z',
  open: 'M14 3h7v7M21 3 10 14M9 4H5q-2 0-2 2v13q0 2 2 2h13q2 0 2-2v-4',
  terminal: 'M4 4h16q2 0 2 2v12q0 2-2 2H4q-2 0-2-2V6q0-2 2-2ZM6 9l3 3-3 3m6 0h5',
  application: 'M4 3h16q2 0 2 2v14q0 2-2 2H4q-2 0-2-2V5q0-2 2-2ZM2 9h20M6 6h.1M9 6h.1',
  eye: 'M2 12Q12-4 22 12 12 28 2 12ZM16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0Z',
  clock: 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0ZM12 6v6l4 2',
}

function icon(name, size = 18) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="${name=='pin'?'currentColor':'none'}" stroke="currentColor" stroke-width="${name=='more'?3.4:1.55}" stroke-linejoin="round" stroke-linecap="round"><path d="${strokes[name]||''}"/></svg>`
}
const colors = {
  back: ['#ffe278', '#ffae05', '#ef8500'],
  front: ['#ffe884', '#ffd452', '#ffb416'],
  paper: ['#fff', '#eaf1fa', '#a8bcd0'],
  blue: ['#58dbff', '#1389eb', '#1747bd'],
  green: ['#57edc3', '#13be91', '#008669'],
  red: ['#ff9896', '#ff505b', '#cc154b'],
  violet: ['#c595ff', '#9060f2', '#5834b2'],
  steel: ['#b8c5d4', '#6c8098', '#40516a'],
  sky: ['#84ecff', '#38bffa', '#107acf'],
  gold: ['#ffe953', '#ffb512', '#ff881e'],
  teal: ['#63d6ff', '#007bdd', '#2747ce']
}
$('#paints').innerHTML = Object.entries(colors).map(([k, v]) =>
  `<linearGradient id="g${k}" x2="0.22" y2="1"><stop stop-color="${v[0]}"/><stop offset=".58" stop-color="${v[1]}"/><stop offset="1" stop-color="${v[2]}"/></linearGradient>`
  ).join('')
const svg = (body, size, box = 64) =>
  `<svg width="${size}" height="${size}" viewBox="0 0 ${box} ${box}" fill="none">${body}</svg>`
const monitor =
  `<rect x="28" y="41" width="8" height="13" fill="#7287a1"/><rect x="16" y="52" width="32" height="5" rx="2.5" fill="url(#gsteel)"/><rect x="2" y="7" width="60" height="40" rx="5" fill="#30557d"/><rect x="5" y="10" width="54" height="34" rx="2" fill="url(#gblue)"/><path d="M5 40Q22 21 38 32T59 24v20H5" fill="#0440bb" opacity=".42"/>`
const badges = {
  desktop: monitor,
  download: '<path d="M30 2h5q4 0 4 4v32l11-11c6-6 15 3 9 10L37 59q-5 5-10 0L5 37c-6-7 3-16 9-10l11 11V6q0-4 5-4Z" fill="url(#ggreen)" stroke="#059873" stroke-width="1"/>',
  document: '<path d="M12 6q0-4 5-4h22l14 14v41q0 5-5 5H17q-5 0-5-5Z" fill="url(#gpaper)" stroke="#a1bfdc"/><path d="M39 2v10q0 5 5 5h9" fill="#7abffa"/><path d="M21 26h23M21 35h23M21 44h16" stroke="#2887dd" stroke-width="4" stroke-linecap="round"/>',
  picture: '<rect x="2" y="7" width="60" height="50" rx="6" fill="url(#gsky)"/><circle cx="44" cy="21" r="7" fill="#fff49c"/><path d="M2 43 19 25q3-3 6 0l28 32H8q-6 0-6-6Z" fill="#1263b9"/><path d="M21 57 43 34q3-3 6 0l13 13v4q0 6-7 6Z" fill="url(#ggreen)"/>',
  music: '<path d="M17 15q0-5 5-6l31-7q5-1 5 4v38c0 12-22 16-22 4 0-7 8-11 15-10V18l-27 6v28c0 12-22 16-22 4 0-7 8-11 15-10Z" fill="url(#gred)" stroke="#d82858"/>',
  video: '<rect x="3" y="8" width="58" height="48" rx="7" fill="url(#gviolet)"/><path d="M25 21v22l19-11Z" fill="white"/><path d="M9 14h46M9 50h46" stroke="#ede2ff" stroke-width="4" stroke-dasharray="6 5"/>',
}
const phone = '<rect x="14" y="2" width="36" height="60" rx="8" fill="#263e60"/><rect x="17" y="5" width="30" height="54" rx="5" fill="url(#gblue)"/><path d="M17 40Q26 26 47 21v33q0 5-5 5H22q-5 0-5-5Z" fill="#3441bc" opacity=".58"/><rect x="26" y="6" width="12" height="4" rx="2" fill="#263e60"/><path d="M26 55h12" stroke="white" stroke-width="2.5" stroke-linecap="round"/>'
const art = {
  phone,
  devices: '<rect x="2" y="5" width="45" height="53" rx="6" fill="#355373"/><rect x="5" y="8" width="39" height="47" rx="3" fill="url(#gviolet)"/><g transform="translate(24 15) scale(.77)">' + phone + '</g>',
  usb: '<rect x="19" y="2" width="26" height="23" rx="2" fill="url(#gsteel)"/><path d="M25 7v7m14-7v7" stroke="#304462" stroke-width="5"/><path d="M11 20h42v16q0 11-13 13v13H24V49Q11 47 11 36Z" fill="url(#gteal)"/><circle cx="32" cy="34" r="5" fill="#d5fff9"/>',
  ...badges,
  pc: monitor,
  network: '<circle cx="32" cy="32" r="30" fill="url(#gteal)"/><g stroke="#e8faff" stroke-width="3.3"><ellipse cx="32" cy="32" rx="14" ry="28"/><path d="M4 32h56M9 15q23 10 46 0M9 49q23-10 46 0"/></g>',
  home: '<path d="M9 26 32 7 55 26v28q0 5-5 5H14q-5 0-5-5Z" fill="url(#gblue)"/><path d="M3 29 29 5q3-3 6 0l26 24q3 7-5 7L32 14 8 36q-8 0-5-7" fill="#2458b5"/><path d="M25 59V41q0-3 3-3h8q3 0 3 3v18Z" fill="#effaff"/>',
  stars: '<path d="M28 6q4-8 8 0l7 14 15 2q8 1 2 7L49 40l3 16q1 7-6 4l-14-8-14 8q-7 3-6-4l3-16L4 29q-6-6 2-7l15-2Z" fill="url(#ggold)"/>',
  gallery: '<rect x="1" y="6" width="49" height="44" rx="8" fill="#9e68ed" transform="rotate(-9 26 28)"/><g transform="translate(7 9) scale(.91)">' +
    badges.picture + '</g>',
  drive: '<path d="M3 39 12 12q1-3 6-3h29q4 0 5 3l9 27v11H3Z" fill="url(#gpaper)" stroke="#8794a2"/><rect x="2" y="36" width="60" height="18" rx="5" fill="url(#gsteel)"/><path d="M9 44h28" stroke="#e2f0fa" stroke-width="3"/><circle cx="52" cy="45" r="3" fill="#7aff94"/>',
  user: '<circle cx="32" cy="32" r="31" fill="url(#gteal)"/><circle cx="32" cy="22" r="11" fill="white"/><path d="M13 46c0-15 38-15 38 0q-19 20-38 0" fill="#eefaff"/>'
}

function folder(type, size) {
  const badge = badges[type]
  return svg(`<g transform="translate(0 1)">
 <path d="M5 21q0-7 7-7h25q4 0 7 3l6 6h33q8 0 8 7v45q0 7-7 7H12q-7 0-7-7Z" fill="url(#gback)" stroke="#e39812" stroke-width=".7"/>
 <path d="M9 28h76v40H9" fill="#d78405" opacity=".5"/>
 <rect x="10" y="26" width="76" height="42" rx="3" fill="#fff5c3"/>
 <rect x="9" y="30" width="78" height="43" rx="3" fill="url(#gpaper)"/>
 <path d="M4 38q0-5 5-5h34q5 0 8-3l4-3q3-2 6-2h26q6 0 6 6l-2 46q0 6-7 6H12q-6 0-6-6Z" fill="url(#gfront)" stroke="#efa321" stroke-width=".7"/>
 <path d="M5 38q0-4 5-4h33q5 0 9-3l4-3q2-2 6-2h24q5 0 6 4" stroke="#fff4b1" stroke-width="1.7"/>
 <path d="M7 77q1 4 6 4h71q5 0 6-4" stroke="#f9aa19" stroke-width="2"/>
 ${badge?`<g class="badge" transform="translate(43 39) scale(.80)">${badge}</g>`:''}</g>`, size, 96)
}

function glyph(k, size = 20) {
  if (art[k]) return svg(art[k], size)
  return folder('folder', size)
}
const docColors = {
  word: '#246bd6',
  sheet: '#099b62',
  slides: '#e9612d',
  pdf: '#f24444',
  code: '#397ae4',
  zip: '#d99212',
  package: '#8e64d8',
  text: '#348bd7',
  file: '#8796a8'
}

function fileIcon(f, size) {
  if (f.device) return glyph(f.icon, size)
  if (f.dir) return f.icon == 'drive' ? glyph('drive', size) : folder(f.icon, size)
  const k = ({
    film: 'video',
    audio: 'music',
    image: 'picture',
    photo: 'picture'
  })[f.icon]
  if (k) return glyph(k, size)
  const color = docColors[f.icon] || docColors.file
  const label = ({
    pdf: 'PDF',
    word: 'W',
    sheet: 'X',
    slides: 'P',
    code: '‹/›',
    zip: 'ZIP',
    package: '↓'
  })[f.icon]
  return svg(
    `<path d="M11 7q0-4 4-4h23l15 15v39q0 4-4 4H15q-4 0-4-4Z" fill="#f3f8ff" stroke="#a1b4c8" stroke-width="2"/><path d="M38 3v12q0 4 4 4h11" fill="${color}" opacity=".72"/>
 ${label?`<rect x="3" y="23" width="46" height="32" rx="5" fill="${color}"/><text x="26" y="46" text-anchor="middle" fill="white" font-size="${label.length>1?18:24}" font-weight="700">${label}</text>`:`<path d="M19 27h25M19 36h25M19 45h18" stroke="${color}" stroke-width="4"/>`}`,
    size)
}
