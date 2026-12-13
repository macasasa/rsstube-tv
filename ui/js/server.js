// Where the library is kept: on this device, or on an RSSTube server at home that
// every device in the house shares. Connecting is signing in with the name and
// password of the server's page, as on the iPhone; or, with nothing to type but the
// address, the app shows a code and someone signed in to the server lets it in.

import { h, button, t, plural, library, app, padName } from './base.js';
import { open, menu, alert, confirm, toast } from './dialogs.js';
import { focus } from './nav.js';
import { drawCode } from './phone.js';
import * as gate from './gate.js';

// The server went quiet, or removed this device: said once, not on every call that failed.
let lastSaid = 0;
window.host.onServer((what) => {
  if (Date.now() - lastSaid < 30_000) return;
  lastSaid = Date.now();
  toast(what === 'removed' ? t('This device is signed out of the server. Restart RSSTube to sign in again.') : t('Can\'t reach your server. Trying again.'));
});

const problem = (code, detail = {}) => ({
  wrong: t('Wrong name or password.'),
  wait: plural(detail.seconds || 0, 'Too many wrong tries. Try again in {n} second.', 'Too many wrong tries. Try again in {n} seconds.'),
  devices: t('That user has too many devices. Remove one on the server\'s page.'),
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

  const signedIn = await signIn(info.last);
  if (!signedIn) return;
  const outcome = signedIn.code ? await showCode(signedIn.code) : signedIn;
  if (!outcome) return;

  // This device's own library can come along, into a server library that is still empty.
  const state = await library('state');
  const has = state.hasChannels || (await library('sidebar')).playlists.length > 0;
  let bring = false;
  if (has) {
    const answer = await menu({ title: t('Connected as {user}', outcome), message: t('This device has a library of its own. If the library on the server is still empty, it can go there.'),
      items: [{ label: t('Bring This Library'), value: true }, { label: t('Start with the Server\'s'), value: false }] });
    // Backed out of: the key this device was just given goes back.
    if (answer === null) { await app('serverCancel'); return; }
    bring = answer === true;
  }
  toast(t('Moving to the server…'));
  void app('serverFinish', bring);
}

// The server's address, a name and a password, on one panel. `last`: the server this
// device was on before, so coming back is only the password. Resolves with
// {connected, user}, {code: what serverConnect answered} for a code instead, or null.
function signIn(last) {
  return open('prompt', (panel, close) => {
    const field = (type, value, placeholder) => h('input', { type, value, placeholder, spellcheck: false, autocomplete: 'off', autocapitalize: 'off', dataset: { f: '' } });
    const address = field('text', last ? last.address.replace(/^http:\/\//, '') : '', 'nas.local:8787');
    const name = field('text', last ? last.user : '', t('Name'));
    const password = field('password', '', t('Password'));
    const fields = [address, name, password];
    const error = h('p.error');
    let busy = false;
    const fail = (text, at) => { error.textContent = text; focus(at); };
    // One answer at a time: a second press while the server is asked does nothing.
    const asking = async (words, ask) => {
      if (busy) return null;
      busy = true;
      error.textContent = words;
      try { return await ask(); } finally { busy = false; }
    };
    const send = async () => {
      if (!address.value.trim()) return fail(t('Type the server\'s address.'), address);
      if (!name.value.trim()) return fail(t('Type your name on the server.'), name);
      if (!password.value) return fail(t('Type your password.'), password);
      const answer = await asking(t('Signing in…'), () => app('serverSignIn', address.value, name.value, password.value));
      if (!answer) return;
      if (answer.connected) { close(answer); return; }
      // "tooMany" from signing in is about that user's devices, not waiting codes.
      const code = answer.error === 'tooMany' ? 'devices' : answer.error;
      fail(problem(code, answer), ['wrong', 'wait', 'devices'].includes(code) ? password : address);
      if (code === 'wrong') password.value = '';
    };
    const useCode = async () => {
      if (!address.value.trim()) return fail(t('Type the server\'s address.'), address);
      const started = await asking(t('Asking for a code…'), () => app('serverConnect', address.value));
      if (!started) return;
      if (started.error) return fail(problem(started.error), address);
      close({ code: started });
    };
    // Enter goes on to the first field still empty, and signs in once none is.
    for (const input of fields) {
      input.addEventListener('send', () => { const empty = fields.find((other) => !other.value.trim()); if (empty && empty !== input) focus(empty); else send(); });
    }
    panel.append(h('h2', t('Sign In to Your Server')),
      h('p.message', t('The server\'s address, as you open it in a browser, and the name and password you use there. The password isn\'t kept on this device.')),
      address, name, password, error,
      h('div.buttons', { dataset: { row: '' } },
        button('pill.primary', { onclick: send }, t('Sign In')),
        button('pill', { onclick: useCode }, t('Use a Code Instead')),
        button('pill', { onclick: () => close(null) }, t('Cancel'))),
      h('p.hint', t('With a controller: {steam} + {x} opens the keyboard.', { steam: padName('Steam'), x: padName('X') })));
  }, { initial: (panel) => [...panel.querySelectorAll('input')].find((input) => !input.value) || panel.querySelector('input') });
}

// A code on screen until someone signed in to the server lets this device in:
// {connected, user}, or null when it ran out or was backed out of.
async function showCode(started) {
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
  if (!outcome) { await app('serverCancel'); return null; }
  if (outcome.error) { await alert(t('The Code Ran Out'), t('Nobody let this device in within 10 minutes. Try again.')); return null; }
  return outcome;
}
