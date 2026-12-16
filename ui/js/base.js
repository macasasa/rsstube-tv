// Small building blocks every screen uses: elements, icons, formatting and text.

// h('div.card', {onclick}, child, 'text') → an element.
export function h(spec, ...rest) {
  const [tag, ...classes] = spec.split('.');
  const element = document.createElement(tag || 'div');
  if (classes.length) element.className = classes.join(' ');
  for (const item of rest.flat(Infinity)) {
    if (item === null || item === undefined || item === false) continue;
    if (item instanceof Node) element.appendChild(item);
    else if (typeof item === 'object') {
      for (const [key, value] of Object.entries(item)) {
        if (value === null || value === undefined || value === false) continue;
        if (key.startsWith('on')) element.addEventListener(key.slice(2), value);
        else if (key === 'dataset') Object.assign(element.dataset, value);
        else if (key in element && key !== 'list') element[key] = value;
        else element.setAttribute(key, value === true ? '' : value);
      }
    } else element.appendChild(document.createTextNode(String(item)));
  }
  return element;
}

// A focusable control. `data-f` is what the controller navigation looks for.
export function button(spec, attributes, ...children) {
  return h(spec.startsWith('button') ? spec : 'button.' + spec, { type: 'button', dataset: { f: '' } }, attributes, ...children);
}

// Line icons, drawn on a 24 grid in the text colour.
const PATHS = {
  inbox: 'M3 13l3-8h12l3 8v6H3zM3 13h5l1 3h6l1-3h5',
  bookmark: 'M6 3h12v18l-6-4-6 4z',
  bookmarkFill: 'M6 3h12v18l-6-4-6 4z',
  clock: 'M12 21a9 9 0 100-18 9 9 0 000 18zM12 7v5l3 2',
  stack: 'M4 8h16v12H4zM7 4h10',
  playlist: 'M4 6h11M4 11h11M4 16h7M16 13l5 3-5 3z',
  music: 'M9 18V5l11-2v13M9 18a3 3 0 11-6 0 3 3 0 016 0zM20 16a3 3 0 11-6 0 3 3 0 016 0z',
  folder: 'M3 6h6l2 2h10v11H3z',
  search: 'M10.5 17a6.5 6.5 0 100-13 6.5 6.5 0 000 13zM15.5 15.5L21 21',
  plus: 'M12 5v14M5 12h14',
  gear: 'M12 15a3 3 0 100-6 3 3 0 000 6zM19 12l2-1-1-3-2 .5-1.5-1.5.5-2-3-1-1 2h-2l-1-2-3 1 .5 2L6 7.5 4 7 3 10l2 1v2l-2 1 1 3 2-.5L7.5 18 7 20l3 1 1-2h2l1 2 3-1-.5-2 1.500-1.500 2 .5 1-3-2-1z',
  refresh: 'M20 12a8 8 0 11-2.300-5.600M20 4v5h-5',
  lock: 'M6 11h12v9H6zM9 11V8a3 3 0 016 0v3',
  unlock: 'M6 11h12v9H6zM9 11V8a3 3 0 015.500-1.500',
  play: 'M7 4l13 8-13 8z',
  pause: 'M7 4h4v16H7zM13 4h4v16h-4z',
  previous: 'M6 5v14M19 5l-10 7 10 7z',
  next: 'M18 5v14M5 5l10 7-10 7z',
  restart: 'M4 5v6h6M4.500 11a8 8 0 111.500 6',
  back10: 'M11 5L6 9l5 4M6 9h7a6 6 0 010 12H8',
  forward10: 'M13 5l5 4-5 4M18 9h-7a6 6 0 000 12h5',
  captions: 'M3 6h18v12H3zM7 13h4M13 13h4M7 10h2M11 10h6',
  quality: 'M4 7h10M18 7h2M4 17h2M10 17h10M16 5v4M8 15v4',
  check: 'M5 12l5 5 9-10',
  chapters: 'M4 6h.01M4 12h.01M4 18h.01M9 6h11M9 12h11M9 18h11',
  checkCircle: 'M12 21a9 9 0 100-18 9 9 0 000 18zM8 12l3 3 5-6',
  playlistAdd: 'M4 6h12M4 11h12M4 16h6M17 13v8M13 17h8',
  moon: 'M20 14a8 8 0 11-10-10 6.500 6.500 0 0010 10z',
  text: 'M5 6h14M5 10h14M5 14h14M5 18h9',
  reload: 'M4 12a8 8 0 0113.700-5.600L20 4v5h-5M20 12a8 8 0 01-13.700 5.600L4 20v-5h5',
  shuffle: 'M3 7h4l10 10h4M3 17h4l3-3M14 10l3-3h4M18 4l3 3-3 3M18 14l3 3-3 3',
  repeat: 'M5 9a3 3 0 013-3h11M16 3l3 3-3 3M19 15a3 3 0 01-3 3H5M8 21l-3-3 3-3',
  more: 'M6 12h.010M12 12h.010M18 12h.010',
  user: 'M12 12a4 4 0 100-8 4 4 0 000 8zM4 21a8 8 0 0116 0',
  chevron: 'M9 5l7 7-7 7',
  close: 'M6 6l12 12M18 6L6 18',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
  server: 'M4 4h16v7H4zM4 13h16v7H4zM8 7.500v.010M8 16.500v.010',
  link: 'M10 14a4 4 0 005.700 0l3-3a4 4 0 00-5.700-5.700l-1 1M14 10a4 4 0 00-5.700 0l-3 3a4 4 0 005.700 5.700l1-1',
  up: 'M12 19V5M6 11l6-6 6 6',
  down: 'M12 5v14M6 13l6 6 6-6',
  info: 'M12 21a9 9 0 100-18 9 9 0 000 18zM12 11v6M12 7.500v.010',
  eye: 'M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 15a3 3 0 100-6 3 3 0 000 6z',
  tv: 'M3 6h18v12H3zM8 21h8',
  download: 'M12 4v11M7 11l5 5 5-5M5 20h14',
  upload: 'M12 16V5M7 9l5-5 5 5M5 20h14',
  phone: 'M8 3h8v18H8zM11 18h2',
  power: 'M12 3v9M6.500 6.500a8 8 0 1011 0',
  gamepad: 'M7 7h10a5 5 0 015 5v2a3 3 0 01-5.500 1.700L15 14H9l-1.500 1.700A3 3 0 012 14v-2a5 5 0 015-5zM7 10v3M5.500 11.500h3M16 10.500h.010M18 12.500h.010'
};

// The controller's buttons for what the screen on top does, at the bottom right, as
// Steam's Game Mode shows them: [['A', 'Select'], ['B', 'Back']]. Each can be clicked
// (nav.js), and none takes the focus: the directions pass them by.
export function hintBar(pairs) {
  return h('footer.hints', pairs.map(([key, label]) => h('button.hint', { type: 'button', tabIndex: -1, dataset: { pad: key } }, padKey(key), label)));
}

// ---- A controller's buttons, by the names on the controller in hand. The screens
// name them as on an Xbox pad (A is the bottom face button, LB the left bumper);
// a PlayStation controller has shapes and L1/R1 in the same places. The family is
// <html data-buttons>, which nav.js keeps on the controller used last.
const SHAPES = {
  A: 'M6.500 6.500l11 11M17.500 6.500l-11 11', // cross
  B: 'M12 18.500a6.500 6.500 0 100-13 6.500 6.500 0 000 13z', // circle
  X: 'M6 6h12v12H6z', // square
  Y: 'M12 5l7.500 13h-15z' // triangle
};
const PLAYSTATION = { A: 'Cross', B: 'Circle', X: 'Square', Y: 'Triangle', LB: 'L1', RB: 'R1', LT: 'L2', RT: 'R2', Start: 'Options', Steam: 'PS' };

export const buttonFamily = () => document.documentElement.dataset.buttons || 'xbox';

// A button as a key cap holding both families; CSS shows the one in hand.
export function padKey(key) {
  if (!(key in PLAYSTATION)) return h('kbd', key);
  const shape = SHAPES[key] ? shapeIcon(SHAPES[key]) : PLAYSTATION[key];
  return h('kbd', h('span.for-xbox', key), h('span.for-playstation', shape));
}

// A button's name inside a sentence: "L1", "Square".
export const padName = (key) => (buttonFamily() === 'playstation' && PLAYSTATION[key]) || key;

function shapeIcon(path) {
  const svg = icon('info');
  svg.firstChild.setAttribute('d', path);
  svg.setAttribute('class', 'icon shape');
  return svg;
}

export function icon(name, filled = false) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('class', 'icon' + (filled ? ' filled' : ''));
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  path.setAttribute('d', PATHS[name] || PATHS.info);
  svg.appendChild(path);
  return svg;
}

// ---- Folder icons. A folder's icon is kept by a name every RSSTube knows; the names
// and RSSTube's own drawing of each are the server's, one set for the TV and the web
// client, asked for once. A name from a later version shows as the plain folder.
let folderIconGroups = [];
export async function loadFolderIcons() {
  try { folderIconGroups = await app('folderIcons'); } catch { folderIconGroups = []; }
}
// [{title, icons: [{name, path}]}], in the order a picker shows them.
export const folderIcons = () => folderIconGroups;
export function folderIcon(name) {
  const found = name && folderIconGroups.flatMap((group) => group.icons).find((item) => item.name === name);
  if (!found) return icon('folder');
  const svg = icon('folder');
  svg.firstChild.setAttribute('d', found.path);
  return svg;
}
// What an icon is called where it has to be said: "TV", "Music".
export const folderIconLabel = (name) => t((name === 'tv' ? 'TV' : name.charAt(0).toUpperCase() + name.slice(1)) + '|icon');

// ---- Text. Every string goes through t(), English as the key. The app's language is
// the system's (main.js picks it; a table per language in lang/), and it is here
// before any screen is drawn: every module that says anything waits for this one.
// English needs no table. {name} is replaced from `values`. Where one English word
// means two things ("History" the list, and the past), a phrase ends in "|context":
// the tables tell them apart, and the context is never shown.
const spoken = (await window.host.app('language').catch(() => null)) || { language: 'en', strings: {} };
// The language on the screen: dates and numbers are said in it too.
export const language = spoken.language;
const dictionary = spoken.strings;
document.documentElement.lang = language;
export function t(text, values) {
  const template = dictionary[text] || text.replace(/\|\w+$/, '');
  return values ? template.replace(/\{(\w+)\}/g, (whole, key) => (key in values ? values[key] : whole)) : template;
}
// A phrase with a number in it, {n}: `one` where the language counts it as one
// (French counts none as one too), `many` otherwise.
const counts = new Intl.PluralRules(language);
export const plural = (n, one, many, values) => t(counts.select(n) === 'one' ? one : many, { n, ...values });
// Sentences one after another. Japanese puts nothing between them.
export const sentences = (...parts) => parts.filter(Boolean).join(language === 'ja' ? '' : ' ');

// "3:14", "1:02:03"
export function clock(seconds) {
  const total = Math.max(0, Math.floor(seconds || 0));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const rest = String(total % 60).padStart(2, '0');
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${rest}` : `${minutes}:${rest}`;
}

// "2 hr, 40 min" for a playlist's total length.
export function length(seconds) {
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return t('{n} min', { n: Math.max(1, minutes) });
  return minutes % 60 ? t('{h} hr, {m} min', { h: Math.floor(minutes / 60), m: minutes % 60 }) : t('{h} hr', { h: Math.floor(minutes / 60) });
}

const relative = new Intl.RelativeTimeFormat(language, { numeric: 'auto' });
// "3 days ago", "yesterday"
export function ago(timestamp) {
  if (!timestamp) return '';
  const seconds = (timestamp - Date.now()) / 1000;
  for (const [unit, size] of [['year', 31_557_600], ['month', 2_629_800], ['week', 604_800], ['day', 86_400], ['hour', 3600], ['minute', 60]]) {
    if (Math.abs(seconds) >= size) return relative.format(Math.round(seconds / size), unit);
  }
  return relative.format(0, 'minute');
}

export async function library(method, ...values) {
  const answer = await window.host.library(method, ...values);
  // The state names each profile's picture by a version, not the picture itself:
  // the ones that changed are fetched before anything draws them.
  if (method === 'state' && answer) await loadPhotos(answer.profiles || []);
  return answer;
}
export const app = (method, ...values) => window.host.app(method, ...values);
export const debug = window.host.debug || {};

// hq720 is missing for some old uploads; hqdefault always exists. A video the server
// holds has its picture there too, so a list shows without the internet.
export function thumbnail(video) {
  const { videoID } = video;
  if (video.onServer) {
    return h('img', { src: `rsstube-media://server/${videoID}/thumbnail`, loading: 'lazy', alt: '', draggable: false,
      onerror: (event) => event.target.replaceWith(thumbnail({ videoID })) });
  }
  // A missing hq720 comes back as YouTube's grey 120×90 picture, not always as an
  // error, so a picture that small falls back too.
  const fallBack = (image) => {
    if (!image.dataset.fallback) { image.dataset.fallback = '1'; image.src = `https://i.ytimg.com/vi/${videoID}/hqdefault.jpg`; }
  };
  return h('img', { src: `https://i.ytimg.com/vi/${videoID}/hq720.jpg`, loading: 'lazy', alt: '', draggable: false,
    onerror: (event) => fallBack(event.target),
    onload: (event) => { if (event.target.naturalWidth <= 120) fallBack(event.target); } });
}

// Profiles' pictures, as data addresses, kept while their version stays the same.
const photos = new Map();

async function loadPhotos(profiles) {
  await Promise.all(profiles.filter((profile) => profile.photoVersion && photos.get(profile.id)?.version !== profile.photoVersion).map(async (profile) => {
    // One that can't be fetched now shows the initial and is asked for again next time.
    const url = await window.host.library('profilePhoto', profile.id).catch(() => null);
    if (url) photos.set(profile.id, { version: profile.photoVersion, url });
  }));
}

// A profile's picture when it has one, its initial otherwise.
export function profileAvatar(profile) {
  const photo = photos.get(profile.id);
  return avatar(profile.name || 'R', profile.id, profile.photoVersion && photo?.version === profile.photoVersion ? photo.url : null);
}

// A profile or channel without a picture: its first letter on a colour derived
// from its ID, so it's the same everywhere.
export function avatar(name, id, imageURL = null) {
  if (imageURL) return h('img.avatar', { src: imageURL, alt: '', loading: 'lazy', draggable: false });
  let hash = 0;
  for (const character of String(id)) hash = (hash * 31 + character.codePointAt(0)) % 360;
  const letter = [...String(name || '?').trim()][0] || '?';
  return h('span.avatar.letter', { style: `background: hsl(${hash} 55% 42%)` }, letter.toUpperCase());
}
