// Questions and choices, each a layer over whatever is on screen: a menu, a
// confirmation, a text prompt, a number pad, a page of rows, and short notices.

import { h, button, icon, t, app, hintBar, padKey, padName } from './base.js';
import { pushLayer, popLayer, focus, topLayer } from './nav.js';

const stage = () => document.getElementById('overlays');

const SELECT_BACK = () => [['A', t('Select')], ['B', t('Back')]];

// A panel over the screen. `build(panel, close)` fills it; it resolves with what
// `close` was given, or null when backed out of. `hints`: its buttons, as hintBar's.
export function open(kind, build, { initial, hints = SELECT_BACK() } = {}) {
  return new Promise((resolve) => {
    let layer;
    const close = (value) => {
      if (!layer) return;
      popLayer(layer);
      backdrop.remove();
      layer = null;
      resolve(value);
    };
    const panel = h('div.panel.' + kind);
    const backdrop = h('div.backdrop', { onmousedown(event) { if (event.target === backdrop) close(null); } }, panel, hintBar(hints));
    build(panel, close);
    stage().appendChild(backdrop);
    layer = pushLayer({ root: backdrop, onBack: () => close(null), initial: initial ? () => initial(panel) : null });
  });
}

// items: [{label, value, icon, detail, checked, danger}], or {heading} between groups.
// Resolves with the chosen value, or null when backed out of.
export function menu({ title, message, items, selected }) {
  return open('menu', (panel, close) => {
    if (title) panel.appendChild(h('h2', title));
    if (message) panel.appendChild(h('p.message', message));
    const list = h('div.menu-items', { dataset: { row: 'trap' } });
    for (const item of items.filter(Boolean)) {
      if (item.heading) { list.appendChild(h('div.menu-heading', item.heading)); continue; }
      list.appendChild(button('menu-item' + (item.danger ? '.danger' : ''), {
        dataset: { value: String(item.value), scroll: 'nearest' }, onclick: () => close(item.value)
      },
      item.leading || (item.icon ? icon(item.icon) : null),
      h('span.label', item.label, item.detail ? h('small', item.detail) : null),
      item.checked ? icon('check') : null));
    }
    panel.appendChild(list);
  }, { initial: (panel) => (selected !== undefined && panel.querySelector(`[data-value="${CSS.escape(String(selected))}"]`)) || null });
}

export async function confirm({ title, message, ok, danger = false }) {
  return (await menu({ title, message, items: [{ label: ok, value: true, danger }, { label: t('Cancel'), value: false }], selected: danger ? false : true })) === true;
}

export function alert(title, message) {
  return menu({ title, message, items: [{ label: t('OK'), value: true }] });
}

// A line of text. `check(value)` returns an error message to show, or nothing.
// Typing happens with a keyboard, or with Steam's on-screen one (Steam + X).
export function prompt({ title, message, value = '', placeholder = '', ok = t('Done'), paste = false, check = null }) {
  return open('prompt', (panel, close) => {
    const input = h('input', { type: 'text', value, placeholder, spellcheck: false, autocomplete: 'off', dataset: { f: '' } });
    const error = h('p.error');
    const send = async () => {
      const problem = check ? await check(input.value) : null;
      if (problem) { error.textContent = problem; focus(input); return; }
      close(input.value);
    };
    input.addEventListener('send', send);
    panel.append(h('h2', title), message ? h('p.message', message) : '', input, error,
      h('div.buttons', { dataset: { row: '' } },
        button('pill.primary', { onclick: send }, ok),
        paste ? button('pill', { async onclick() { input.value = (await app('paste')).trim(); error.textContent = ''; focus(input); } }, t('Paste')) : null,
        button('pill', { onclick: () => close(null) }, t('Cancel'))),
      h('p.hint', t('With a controller: {steam} + {x} opens the keyboard.', { steam: padName('Steam'), x: padName('X') })));
  }, { initial: (panel) => panel.querySelector('input') });
}

// A number pad for the parental gate: a sum, or the parent's PIN. `check(digits)`
// says whether that opens it; `renew()` gives a new question after a wrong answer.
export function numberPad({ title, message, length = null, check, renew = null, extra = null }) {
  return open('pad', (panel, close) => {
    let digits = '';
    const heading = h('h2', title);
    const prompt_ = h('p.message', message);
    const display = h('div.pad-display');
    const draw = () => { display.textContent = length ? '•'.repeat(digits.length).padEnd(length.max, '·') : digits || ' '; };
    const submit = async () => {
      if (!digits) return;
      const result = await check(digits);
      if (result) { close(result); return; }
      digits = '';
      panel.classList.remove('shake');
      void panel.offsetWidth;
      panel.classList.add('shake');
      if (renew) prompt_.textContent = await renew();
      draw();
    };
    const press = (digit) => { if (digits.length < (length ? length.max : 4)) { digits += digit; draw(); } };
    const keys = h('div.pad-keys');
    for (const key of ['1', '2', '3', '4', '5', '6', '7', '8', '9', '⌫', '0', '✓']) {
      keys.appendChild(button('pad-key' + (key === '✓' ? '.primary' : ''), {
        dataset: { key, scroll: 'nearest' },
        onclick() { if (key === '⌫') { digits = digits.slice(0, -1); draw(); } else if (key === '✓') submit(); else press(key); }
      }, key));
    }
    // A keyboard's digits work too.
    panel.addEventListener('keydown', (event) => {
      if (/^\d$/.test(event.key)) { press(event.key); event.stopPropagation(); }
    });
    panel.append(heading, prompt_, display, keys);
    if (extra) panel.appendChild(button('pill', { onclick: () => close(extra.value) }, extra.label));
    draw();
  }, { initial: (panel) => panel.querySelector('[data-key="5"]'), hints: [['A', t('Press')], ['B', t('Back')]] });
}

const pages = []; // the ones open, each over the one before
// Back to the screen under every page: a video plays there.
export function closePages() { for (const open of [...pages].reverse()) open.close(); }

// A full page of rows (Settings and everything under it). `build(page)` fills it
// and is called again by page.refresh() after a row changed something.
// A row: {label, detail, value, icon, danger, onSelect} or {heading} or {note}.
export function page({ title, build }) {
  return new Promise((resolve) => {
    const body = h('div.page-body', { dataset: { row: 'trap' } });
    const root = h('div.page', h('header', h('h1', title)), body, hintBar(SELECT_BACK()));
    let layer;
    const api = {
      close() { if (!layer) return; pages.splice(pages.indexOf(api), 1); popLayer(layer); root.remove(); layer = null; resolve(); },
      async refresh() {
        // The old rows stay until the new ones are there, so nothing blinks, and the page
        // stays where it was scrolled to: a row that changed by itself moves nothing.
        const rows = (await build(api)).filter(Boolean).map((row) => drawRow(row, api));
        if (!layer) return;
        const isFirst = !body.firstChild;
        const focused = body.contains(document.activeElement) ? document.activeElement.dataset.id : null;
        const [scrolled, place] = [body.scrollTop, [...body.querySelectorAll('[data-f]')].indexOf(document.activeElement)];
        body.replaceChildren(...rows);
        body.scrollTop = scrolled;
        // A dialog over the page keeps the focus, and gives it back to a row that is gone.
        if (topLayer() !== layer) return;
        const controls = [...body.querySelectorAll('[data-f]')];
        const same = focused && body.querySelector(`[data-id="${CSS.escape(focused)}"]`);
        if (isFirst) focus(controls[0]);
        else if (same) same.focus({ preventScroll: true });
        else focus(controls[Math.min(Math.max(place, 0), controls.length - 1)], 'nearest');
      }
    };
    stage().appendChild(root);
    pages.push(api);
    layer = pushLayer({ root, onBack: () => api.close(), initial: () => body.querySelector('[data-f]') });
    api.refresh();
  });
}

// A row that opens a page says so with a chevron, also beside its value ({next: true});
// one that toggles or asks in a menu shows only its value.
function drawRow(row, api) {
  // An empty heading is a gap between groups, never an empty row to land on.
  if ('heading' in row) return h('h3.row-heading', row.heading);
  // One with an id is written anew while the page is up, and takes no room while empty.
  if ('note' in row) return h('p.row-note', row.id ? { dataset: { id: row.id } } : {}, row.note);
  // A guide to the controller: [['A', 'Select'], ...] in two columns.
  if (row.keys) return h('div.key-guide', row.keys.map(([key, label]) => h('span', padKey(key), label)));
  // Information shaped as a row, which the focus passes over.
  if (row.static) return h('div.row.static', row.leading || null, h('span.label', row.label, row.detail ? h('small', row.detail) : null), row.value !== undefined ? h('span.value.live', row.value) : null);
  return button('row' + (row.danger ? '.danger' : ''), {
    dataset: { id: row.id || row.label },
    async onclick() { if (row.onSelect && (await row.onSelect(api)) !== false) api.refresh(); }
  },
  row.icon ? icon(row.icon) : (row.leading || null),
  h('span.label', row.label, row.detail ? h('small', row.detail) : null, row.bar ? h('span.row-bar', h('i')) : null),
  row.value !== undefined ? h('span.value' + (row.value === true ? '.on' : ''), row.value === true ? t('On') : row.value === false ? t('Off') : row.value) : null,
  row.onSelect && (row.value === undefined || row.next) ? icon('chevron') : null);
}

let toastTimer = null;
// A short notice at the bottom of the screen that goes away by itself.
export function toast(text) {
  const element = document.getElementById('toast');
  element.textContent = text;
  element.classList.add('shown');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => element.classList.remove('shown'), 3200);
}

// What went wrong with YouTube, said the same way everywhere.
export function problem(code) {
  return {
    offline: t('No connection. Check the network and try again.'),
    busy: t('YouTube isn\'t responding right now. Try again in a while.'),
    notYouTube: t('Not a YouTube link.'),
    notFound: t('Couldn\'t add this channel.'),
    videoNotFound: t('Couldn\'t find this video.'),
    playlistNotFound: t('Couldn\'t add this playlist. It may be private or deleted.'),
    mixNotFound: t('Couldn\'t add this mix.'),
    personalList: t('This list belongs to a YouTube account, and RSSTube has none, so it can\'t be followed.'),
    damagedShared: t('Couldn\'t read this playlist. The link may have been cut short.'),
    malformed: t('This file couldn\'t be read.')
  }[code] || t('Something went wrong.');
}
