// Where the library is kept: on this device, or on an RSSTube server at home that
// every device in the house shares. Connecting never asks for a password here: the
// app shows a code, and someone signed in to the server lets it in.

import { h, button, t, library, app } from './base.js';
import { open, menu, prompt, alert, confirm, toast } from './dialogs.js';
import { drawCode } from './phone.js';
import * as gate from './gate.js';

// The server went quiet, or removed this device: said once, not on every call that failed.
let lastSaid = 0;
window.host.onServer((what) => {
  if (Date.now() - lastSaid < 30_000) return;
  lastSaid = Date.now();
  toast(what === 'removed' ? t('This device was removed from the server. Restart RSSTube.') : t('Can\'t reach your server. Trying again.'));
});

const problem = (code) => ({
  address: t('That doesn\'t look like an address. Try something like nas.local:8787'),
  unreachable: t('Nothing answers there. Check the address, and that this device is on the same network.'),
  notServer: t('Something answers there, but it isn\'t an RSSTube server.'),
  needsSetup: t('That server has no user yet. Open it in a browser first and make one.'),
  tooMany: t('The server has too many devices waiting. Try again in a few minutes.')
}[code] || t('Something went wrong.'));

// What Settings shows on the Library Storage row.
export const storageName = (info) => (info.mode === 'server' ? t('RSSTube Server') : t('This Device'));

// Library Storage: one choice, this device or an RSSTube server, each saying who keeps
// the library. Choosing the other one is the whole move, with a question first.
export async function openServer() {
  // The whole library moves: a parent's decision, with the PIN when there is one.
  if (!(await gate.requireParent({ strong: true }))) return;
  const info = await app('serverInfo');
  const onServer = info.mode === 'server';
  const choice = await menu({ title: t('Library Storage'),
    message: onServer ? t('This device uses the library on {address}, as {user}.', info) : t('Channels, playlists and what is watched are kept on this device.'),
    selected: onServer ? 'server' : 'device',
    items: [
      { label: t('This Device'), value: 'device', icon: 'tv', checked: !onServer, detail: t('The library is this device\'s alone.') },
      { label: t('RSSTube Server'), value: 'server', icon: 'link', checked: onServer, detail: t('One library for every device at home, on a server of your own.') }
    ] });
  if (!choice || choice === (onServer ? 'server' : 'device')) return;
  if (onServer) {
    if (!(await confirm({ title: t('Disconnect from the Server?'), message: t('RSSTube goes back to this device\'s own library. The library on the server stays as it is.'), ok: t('Disconnect'), danger: true }))) return;
    toast(t('Disconnecting…'));
    void app('serverDisconnect');
    return;
  }

  let started = null;
  const address = await prompt({ title: t('Connect to a Server'), placeholder: 'nas.local:8787', ok: t('Connect'), paste: true,
    message: t('The server\'s address, as you open it in a browser.'),
    check: async (value) => {
      if (!value.trim()) return t('Type the server\'s address.');
      started = await app('serverConnect', value);
      return started.error ? problem(started.error) : null;
    } });
  if (address === null || !started || started.error) return;

  // The code stays up until someone lets this device in, it runs out, or Back.
  let timer = null;
  const outcome = await open('phone', (panel, close) => {
    const state = h('p.state', t('Waiting to be let in…'));
    panel.append(started.qr ? drawCode(started.qr) : h('div'), h('div.words',
      h('h2', t('Let This Device In')),
      h('p.message', t('On a phone or computer, open {address} and sign in. Then type this code, or scan the picture.', { address: started.address.replace(/^https?:\/\//, '') })),
      h('p.link-code', started.code.replace(/(.{4})/, '$1 ')),
      state,
      h('div.buttons', { dataset: { row: '' } }, button('pill', { onclick: () => close(null) }, t('Cancel')))));
    const ask = async () => {
      const answer = await app('serverPoll');
      if (answer.connected) { close(answer); return; }
      if (answer.error) { close({ error: answer.error }); return; }
      timer = setTimeout(ask, 2000);
    };
    timer = setTimeout(ask, 2000);
  });
  clearTimeout(timer);
  if (!outcome) { await app('serverCancel'); return; }
  if (outcome.error) { await alert(t('The Code Ran Out'), t('Nobody let this device in within 10 minutes. Try again.')); return; }

  // This device's own library can come along, into a server library that is still empty.
  const state = await library('state');
  const has = state.hasChannels || (await library('sidebar')).playlists.length > 0;
  let bring = false;
  if (has) {
    const answer = await menu({ title: t('Connected as {user}', outcome), message: t('This device has a library of its own. If the library on the server is still empty, it can go there.'),
      items: [{ label: t('Bring This Library'), value: true }, { label: t('Start with the Server\'s'), value: false }] });
    bring = answer === true;
  }
  toast(t('Moving to the server…'));
  void app('serverFinish', bring);
}
