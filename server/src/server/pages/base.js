// What every part of the server's pages uses: talking to the server, building
// elements, icons, and saying times and refusals in words.
//
// Everything on the page is built from text (textContent), never from markup, so a
// name someone typed or a video title can't become part of the page.

// ---- Text. Every string goes through t(), English as the key. The language is the
// first one the browser asks for that RSSTube speaks; its table is the TV app's too
// (lang/ in the repository). English needs no table, and is what shows when a table
// can't be fetched. {name} is replaced from `values`. Where one English word means
// two things ("History" the list, and the past), a phrase ends in "|context": the
// tables tell them apart, and the context is never shown.
const LANGUAGES = ['de', 'es', 'fr', 'it', 'ja', 'pt'];
const asked = (navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language || 'en'])
  .map((tag) => String(tag).toLowerCase().split('-')[0]).find((code) => code === 'en' || LANGUAGES.includes(code)) || 'en';
let dictionary = {};
let spoken = 'en';
if (asked !== 'en') {
  try {
    const response = await fetch(`/lang/${asked}.json`);
    if (response.ok) { dictionary = await response.json(); spoken = asked; }
  } catch { /* English */ }
}
document.documentElement.lang = spoken;
// The language on the page: dates and numbers are said in it too.
export const language = spoken;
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

// What the server's refusals mean, said to a person.
const SAID = {
  empty: t('Type a name.'), long: t('That name is too long.'), taken: t('That name is taken.'),
  weak: t('Use a longer password that is harder to guess: at least 8 characters.'),
  wrong: t('That name and password don\'t match.'), notAllowed: t('That isn\'t allowed.'), notFound: t('Not found. A code is good for 10 minutes.'),
  lastAdmin: t('There must always be an admin who can sign in.'), tooMany: t('Too many are waiting. Try again in a few minutes.'),
  expired: t('That code has expired.'), malformed: t('This file couldn\'t be read.'), tooBig: t('This file is too large.'), signIn: t('Please sign in again.'),
  broken: t('The server had a problem. Try again.'), bad: t('The server didn\'t understand that.'),
  offline: t('The server can\'t reach YouTube right now.'), busy: t('YouTube is busy. Try again in a few minutes.')
};
function wait(seconds) {
  return seconds > 90 ? plural(Math.ceil(seconds / 60), 'Too many tries. Wait {n} minute.', 'Too many tries. Wait {n} minutes.')
    : plural(seconds, 'Too many tries. Wait {n} second.', 'Too many tries. Wait {n} seconds.');
}
export const say = (answer) => (answer.error === 'wait' ? wait(answer.seconds) : SAID[answer.error] || t('Something went wrong.'));

// Who is told when the server says this browser isn't signed in any more.
let onSignedOut = () => {};
export const whenSignedOut = (then) => { onSignedOut = then; };

// One request. The header is what tells the server the request comes from its own
// page: another site can't add it.
export async function ask(method, path, body) {
  let response;
  try {
    response = await fetch(path, { method, credentials: 'same-origin', body: body === undefined ? undefined : JSON.stringify(body),
      headers: { 'X-RSSTube-Request': '1', ...(body === undefined ? {} : { 'Content-Type': 'application/json' }) } });
  } catch {
    return { error: 'broken' };
  }
  let answer = null;
  try { answer = await response.json(); } catch { /* not JSON */ }
  if (response.status === 401 && path !== '/api/me') { onSignedOut(); return { error: 'signIn' }; }
  return answer || { error: 'broken' };
}

// The library's calls and the player's rules: the same names and answers the TV
// app uses (docs/SERVER.md). The page decides nothing the server can.
export const library = async (method, ...values) => {
  const answer = await ask('POST', '/api/library/' + method, values);
  const result = answer && answer.error && !('result' in answer) ? answer : answer.result;
  // The state names each profile's picture by a version, not the picture itself:
  // the ones that changed are fetched before anything draws them.
  if (method === 'state' && result && Array.isArray(result.profiles)) await loadPhotos(result.profiles);
  return result;
};

// Profiles' pictures, as data addresses, kept while their version stays the same.
const photos = new Map();

async function loadPhotos(profiles) {
  await Promise.all(profiles.filter((profile) => profile.photoVersion && photos.get(profile.id)?.version !== profile.photoVersion).map(async (profile) => {
    // One that can't be fetched now shows the initial and is asked for again next time.
    const answer = await ask('POST', '/api/library/profilePhoto', [profile.id]).catch(() => null);
    if (answer && typeof answer.result === 'string') photos.set(profile.id, { version: profile.photoVersion, url: answer.result });
  }));
}

// A profile's picture when it has one, its initial otherwise.
export function profileAvatar(profile, name = profile.name || t('My Profile')) {
  const photo = photos.get(profile.id);
  return avatar(name, profile.id, profile.photoVersion && photo?.version === profile.photoVersion ? photo.url : null);
}
export const rule = async (method, ...values) => {
  const answer = await ask('POST', '/api/rules/' + method, values);
  return answer && answer.error && !('result' in answer) ? answer : answer.result;
};

// h('button.primary', {onclick, dataset}, 'Text', child) → an element.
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

// RSSTube's own icon, the iOS app's, beside the name. Never a stand-in drawn here.
export function mark() { return h('img.mark', { src: '/icon.svg', alt: '' }); }

// Line icons on a 24 grid, in the text colour. The same drawings as the TV app's.
const PATHS = {
  inbox: 'M3 13l3-8h12l3 8v6H3zM3 13h5l1 3h6l1-3h5',
  bookmark: 'M6 3h12v18l-6-4-6 4z',
  clock: 'M12 21a9 9 0 100-18 9 9 0 000 18zM12 7v5l3 2',
  stack: 'M4 8h16v12H4zM7 4h10',
  chevron: 'M9 5l7 7-7 7',
  playlist: 'M4 6h11M4 11h11M4 16h7M16 13l5 3-5 3z',
  music: 'M9 18V5l11-2v13M9 18a3 3 0 11-6 0 3 3 0 016 0zM20 16a3 3 0 11-6 0 3 3 0 016 0z',
  folder: 'M3 6h6l2 2h10v11H3z',
  search: 'M10.5 17a6.5 6.5 0 100-13 6.5 6.5 0 000 13zM15.5 15.5L21 21',
  gear: 'M12 15a3 3 0 100-6 3 3 0 000 6zM19 12l2-1-1-3-2 .5-1.5-1.5.5-2-3-1-1 2h-2l-1-2-3 1 .5 2L6 7.5 4 7 3 10l2 1v2l-2 1 1 3 2-.5L7.5 18 7 20l3 1 1-2h2l1 2 3-1-.5-2 1.500-1.500 2 .5 1-3-2-1z',
  refresh: 'M20 12a8 8 0 11-2.300-5.600M20 4v5h-5',
  lock: 'M6 11h12v9H6zM9 11V8a3 3 0 016 0v3',
  unlock: 'M6 11h12v9H6zM9 11V8a3 3 0 015.500-1.500',
  play: 'M7 4l13 8-13 8z',
  previous: 'M6 5v14M19 5l-10 7 10 7z',
  next: 'M18 5v14M5 5l10 7-10 7z',
  restart: 'M4 5v6h6M4.500 11a8 8 0 111.500 6',
  check: 'M5 12l5 5 9-10',
  checkCircle: 'M12 21a9 9 0 100-18 9 9 0 000 18zM8 12l3 3 5-6',
  playlistAdd: 'M4 6h12M4 11h12M4 16h6M17 13v8M13 17h8',
  shuffle: 'M3 7h4l10 10h4M3 17h4l3-3M14 10l3-3h4M18 4l3 3-3 3M18 14l3 3-3 3',
  repeat: 'M5 9a3 3 0 013-3h11M16 3l3 3-3 3M19 15a3 3 0 01-3 3H5M8 21l-3-3 3-3',
  more: 'M6 12h.010M12 12h.010M18 12h.010',
  user: 'M12 12a4 4 0 100-8 4 4 0 000 8zM4 21a8 8 0 0116 0',
  close: 'M6 6l12 12M18 6L6 18',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
  link: 'M10 14a4 4 0 005.700 0l3-3a4 4 0 00-5.700-5.700l-1 1M14 10a4 4 0 00-5.700 0l-3 3a4 4 0 005.700 5.700l1-1',
  up: 'M12 19V5M6 11l6-6 6 6',
  down: 'M12 5v14M6 13l6 6 6-6',
  info: 'M12 21a9 9 0 100-18 9 9 0 000 18zM12 11v6M12 7.500v.010',
  eye: 'M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 15a3 3 0 100-6 3 3 0 000 6z',
  menu: 'M4 6h16M4 12h16M4 18h16',
  external: 'M14 4h6v6M20 4l-9 9M18 14v6H4V6h6',
  plus: 'M12 5v14M5 12h14',
  top: 'M6 4h12M12 20V9M6 14l6-6 6 6',
  pencil: 'M4 20h4L19 9l-4-4L4 16zM13 7l4 4',
  download: 'M12 4v11M7 10l5 5 5-5M4 20h16',
  server: 'M4 4h16v7H4zM4 13h16v7H4zM8 7.500v.010M8 16.500v.010'
};

export function icon(name, filled = false) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('class', 'icon' + (filled ? ' filled' : ''));
  svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  path.setAttribute('d', PATHS[name] || PATHS.info);
  svg.appendChild(path);
  return svg;
}

// ---- Folder icons. A folder's icon is kept by a name every RSSTube knows; the names
// and RSSTube's own drawing of each are the server's, one set for the TV and this
// page, asked for once. A name from a later version shows as the plain folder.
let folderIconGroups = [];
let folderIconsAsked = null;
export function loadFolderIcons() {
  folderIconsAsked = folderIconsAsked || rule('folderIcons').then((groups) => { if (Array.isArray(groups)) folderIconGroups = groups; else folderIconsAsked = null; });
  return folderIconsAsked;
}
// [{title, icons: [{name, path}]}], in the order a picker shows them.
export const folderIcons = () => folderIconGroups;
export function folderIcon(name) {
  const found = name && folderIconGroups.flatMap((group) => group.icons).find((item) => item.name === name);
  const svg = icon('folder');
  if (found) svg.firstChild.setAttribute('d', found.path);
  return svg;
}
// What an icon is called where it has to be said: "TV", "Music".
export const folderIconLabel = (name) => t((name === 'tv' ? 'TV' : name.charAt(0).toUpperCase() + name.slice(1)) + '|icon');

// "3:14", "1:02:03"
export function clock(seconds) {
  const total = Math.max(0, Math.floor(seconds || 0));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const rest = String(total % 60).padStart(2, '0');
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${rest}` : `${minutes}:${rest}`;
}

// "1.4 GB", "230 MB": files as people count them.
export function fileSize(bytes) {
  const [unit, size] = bytes >= 1e9 ? ['gigabyte', 1e9] : ['megabyte', 1e6];
  return new Intl.NumberFormat(language, { style: 'unit', unit, unitDisplay: 'short', maximumFractionDigits: unit === 'gigabyte' ? 1 : 0 }).format(bytes / size);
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

export const when = (time) => new Date(time).toLocaleDateString(language, { day: 'numeric', month: 'short', year: 'numeric' });

// hq720 is missing for some old uploads; hqdefault always exists. A missing one
// comes back as YouTube's grey 120×90 picture, not always as an error. A video the
// server holds has its picture there too, so a list shows without the internet.
export function thumbnail(video) {
  const { videoID } = video;
  if (video.onServer) {
    return h('img', { src: `/media/${encodeURIComponent(videoID)}/thumbnail`, loading: 'lazy', alt: '', draggable: false,
      onerror: (event) => event.target.replaceWith(thumbnail({ videoID })) });
  }
  const fallBack = (image) => {
    if (!image.dataset.fallback) { image.dataset.fallback = '1'; image.src = `https://i.ytimg.com/vi/${encodeURIComponent(videoID)}/hqdefault.jpg`; }
  };
  return h('img', { src: `https://i.ytimg.com/vi/${encodeURIComponent(videoID)}/hq720.jpg`, loading: 'lazy', alt: '', draggable: false,
    onerror: (event) => fallBack(event.target),
    onload: (event) => { if (event.target.naturalWidth <= 120) fallBack(event.target); } });
}

// A profile or channel without a picture: its first letter on a colour derived
// from its ID, so it's the same everywhere (and the same as on the TV).
export function avatar(name, id, imageURL = null) {
  // A channel's picture is on YouTube; a profile's comes from this server as data.
  if (imageURL && /^(https:\/\/|data:image\/(jpeg|png);base64,)/.test(imageURL)) return h('img.avatar', { src: imageURL, alt: '', loading: 'lazy', draggable: false });
  let hash = 0;
  for (const character of String(id)) hash = (hash * 31 + character.codePointAt(0)) % 360;
  const letter = [...String(name || '?').trim()][0] || '?';
  const element = h('span.avatar.letter', letter.toUpperCase());
  element.style.background = `hsl(${hash} 55% 42%)`;
  return element;
}

// A link to a video on YouTube itself. Never offered in a kid profile.
export const youtubeLink = (videoID) => `https://www.youtube.com/watch?v=${encodeURIComponent(videoID)}`;
