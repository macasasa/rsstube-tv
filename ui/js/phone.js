// Add from Phone: typing a link with a controller is slow, so the TV shows a QR
// code and a phone on the same network does the typing. The phone gets a page from
// this app (see app/phone.js) for pasting links and sending a channel file; each
// link then gets the same question on the TV as one typed into Add from YouTube.

import { h, button, t, app } from './base.js';
import { open, alert, toast, problem } from './dialogs.js';
import { addLink } from './add.js';
import { channelsImported } from './settings.js';
import * as gate from './gate.js';

// The screen that is up now, if any: what a phone sends goes to it.
let current = null;
window.host.onPhone((message) => { if (current) current(message); });

const SVG = 'http://www.w3.org/2000/svg';
// The QR code as one path, with the four light modules around it a reader needs.
export function drawCode(code) {
  const margin = 4;
  const size = code.length + margin * 2;
  let path = '';
  code.forEach((row, y) => row.forEach((dark, x) => { if (dark) path += `M${x + margin} ${y + margin}h1v1h-1z`; }));
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', `0 0 ${size} ${size}`);
  svg.setAttribute('class', 'code');
  svg.setAttribute('shape-rendering', 'crispEdges');
  const shape = document.createElementNS(SVG, 'path');
  shape.setAttribute('d', path);
  shape.setAttribute('fill', '#000');
  svg.appendChild(shape);
  return svg;
}

export async function addFromPhone() {
  if (!(await gate.requireParent())) return;
  // The page's own text goes through t() here, where every other string does.
  const strings = await app('phoneStrings');
  for (const key of Object.keys(strings)) strings[key] = t(strings[key]);
  const door = await app('phoneOpen', strings);
  if (door.error) {
    await alert(t('No Network'), t('Connect this machine to the same Wi-Fi or network as the phone, then try again.'));
    return;
  }

  let isOpen = true;
  let working = false;
  const waiting = [];
  const state = h('p.state', t('Waiting for the phone…'));
  // One link at a time: each has a question to answer before the next.
  const work = async () => {
    if (working) return;
    working = true;
    while (isOpen && waiting.length) {
      const link = waiting.shift();
      state.textContent = waiting.length ? t('{n} more links waiting.', { n: waiting.length }) : t('Waiting for the phone…');
      await addLink(link);
    }
    working = false;
    if (isOpen) state.textContent = t('Done. Send more, or close.');
  };
  current = async (message) => {
    if (message.type === 'links') { waiting.push(...message.links); work(); }
    else if (message.type === 'importing') { state.textContent = t('Adding the channels…'); toast(t('Importing…')); }
    else if (message.type === 'imported') {
      state.textContent = t('Done. Send more, or close.');
      if (message.result.error) await alert(t('Couldn\'t Import'), problem(message.result.error));
      else await channelsImported(message.result);
    }
  };

  await open('phone', (panel, close) => {
    panel.append(drawCode(door.code), h('div.words',
      h('h2', t('Add from Phone')),
      h('p.message', t('Scan this with a phone on the same Wi-Fi. Paste YouTube links there, or send your channels as an OPML file.')),
      h('p.address', door.url.replace(/^http:\/\//, '')),
      state,
      h('div.buttons', { dataset: { row: '' } }, button('pill.primary', { onclick: () => close(null) }, t('Done')))));
  });
  // Closed: the door shuts, and links that hadn't been asked about are dropped.
  isOpen = false;
  current = null;
  waiting.length = 0;
  await app('phoneClose');
}
