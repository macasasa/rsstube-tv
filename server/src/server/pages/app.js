'use strict';
// The server's own pages, for a browser: setting it up, signing in, letting a TV or
// an app in, and looking after devices, users and the library file. Watching
// happens in the app.
//
// Everything on the page is built from text (textContent), never from markup, so a
// name someone typed can't become part of the page.

const app = document.getElementById('app');

// What the server's refusals mean, said to a person.
const SAID = {
  empty: 'Type a name.', long: 'That name is too long.', taken: 'That name is taken.',
  weak: 'Use a longer password that is harder to guess: at least 8 characters.',
  wrong: 'That name and password don\'t match.', notAllowed: 'That isn\'t allowed.', notFound: 'Not found. A code is good for 10 minutes.',
  lastAdmin: 'There must always be an admin who can sign in.', tooMany: 'Too many are waiting. Try again in a few minutes.',
  expired: 'That code has expired.', malformed: 'This file couldn\'t be read.', tooBig: 'This file is too large.', signIn: 'Please sign in again.',
  broken: 'The server had a problem. Try again.', bad: 'The server didn\'t understand that.'
};
const say = (answer) => (answer.error === 'wait'
  ? `Too many tries. Wait ${answer.seconds > 90 ? Math.ceil(answer.seconds / 60) + ' minutes' : answer.seconds + ' seconds'}.`
  : SAID[answer.error] || 'Something went wrong.');

// One request. The header is what tells the server the request comes from its own
// page: another site can't add it.
async function ask(method, path, body) {
  let response;
  try {
    response = await fetch(path, { method, credentials: 'same-origin', body: body === undefined ? undefined : JSON.stringify(body),
      headers: { 'X-RSSTube-Request': '1', ...(body === undefined ? {} : { 'Content-Type': 'application/json' }) } });
  } catch {
    return { error: 'broken' };
  }
  let answer = null;
  try { answer = await response.json(); } catch { /* not JSON */ }
  if (response.status === 401 && path !== '/api/me') { show(signInPage); return { error: 'signIn' }; }
  return answer || { error: 'broken' };
}
const library = async (method, ...values) => {
  const answer = await ask('POST', '/api/library/' + method, values);
  return answer.error ? answer : answer.result;
};

// h('button.primary', {onclick}, 'Text', child)
function h(spec, ...rest) {
  const [tag, ...classes] = spec.split('.');
  const element = document.createElement(tag);
  if (classes.length) element.className = classes.join(' ');
  for (const item of rest.flat()) {
    if (item === null || item === undefined || item === false) continue;
    if (item instanceof Node) element.appendChild(item);
    else if (typeof item === 'object') {
      for (const [key, value] of Object.entries(item)) {
        if (key.startsWith('on')) element.addEventListener(key.slice(2), value);
        else element[key] = value;
      }
    } else element.appendChild(document.createTextNode(String(item)));
  }
  return element;
}

function show(page, ...values) {
  app.replaceChildren();
  page(...values);
}

// A form: fields by name, one button, and a line that says how it went.
// `send(values)` returns the server's answer; `then(answer)` runs when it worked.
function form(fields, button, send, then) {
  const inputs = {};
  const message = h('p.message');
  const submit = h('button.primary', { type: 'submit' }, button);
  const element = h('form', { async onsubmit(event) {
    event.preventDefault();
    submit.disabled = true;
    message.className = 'message';
    message.textContent = '';
    const values = Object.fromEntries(Object.entries(inputs).map(([name, input]) => [name, input.value]));
    const answer = await send(values);
    submit.disabled = false;
    if (answer && answer.error) { message.className = 'message bad'; message.textContent = say(answer); return; }
    then(answer, { message, inputs });
  } });
  element.style.cssText = 'display:flex;flex-direction:column;gap:0.75rem';
  for (const field of fields) {
    inputs[field.name] = h('input' + (field.code ? '.code' : ''), { type: field.type || 'text', name: field.name, value: field.value || '',
      autocomplete: field.autocomplete || 'off', autocapitalize: 'off', spellcheck: false, required: true });
    element.appendChild(h('label', field.label, inputs[field.name]));
  }
  element.append(submit, message);
  return element;
}

const browserName = () => {
  const agent = navigator.userAgent;
  const browser = /Firefox/.test(agent) ? 'Firefox' : /Edg\//.test(agent) ? 'Edge' : /Chrome/.test(agent) ? 'Chrome' : /Safari/.test(agent) ? 'Safari' : 'Browser';
  const system = /iPhone/.test(agent) ? 'iPhone' : /iPad/.test(agent) ? 'iPad' : /Android/.test(agent) ? 'Android' : /Mac/.test(agent) ? 'Mac' : /Windows/.test(agent) ? 'Windows' : /Linux/.test(agent) ? 'Linux' : '';
  return system ? `${browser} on ${system}` : browser;
};

// ---- Before anyone is signed in

function setupPage() {
  app.append(h('h1', 'Set up RSSTube Server'),
    h('section', h('p', 'Make the first user. This one is the admin: it makes the other users and can remove them.'),
      form([{ name: 'name', label: 'Name', autocomplete: 'username' }, { name: 'password', label: 'Password', type: 'password', autocomplete: 'new-password' }],
        'Create Admin', (values) => ask('POST', '/api/setup', { ...values, device: browserName(), cookie: true }), () => start())));
}

function signInPage() {
  app.append(h('h1', 'RSSTube Server'),
    h('section', form([{ name: 'name', label: 'Name', autocomplete: 'username' }, { name: 'password', label: 'Password', type: 'password', autocomplete: 'current-password' }],
      'Sign In', (values) => ask('POST', '/api/sign-in', { ...values, device: browserName(), cookie: true }), () => start())));
}

// ---- Signed in

const when = (time) => new Date(time).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });

async function homePage(me) {
  const user = me.user;
  app.append(h('header', h('h1', 'RSSTube Server'),
    h('div.buttons', h('span', user.name, user.isAdmin ? h('span.tag', 'admin') : null),
      h('button.small', { async onclick() { await ask('POST', '/api/sign-out', {}); show(signInPage); } }, 'Sign Out'))));

  // A TV or an app shows a code (or a QR code that opens this page with it).
  const waitingCode = (location.hash.match(/^#link=([A-Za-z0-9-]{4,12})$/) || [])[1] || '';
  const link = h('section', h('h2', 'Let a device in'),
    h('p', 'On the TV or in the app, choose Connect to a Server. It shows a code: type it here. The device then stays connected until you remove it below.'));
  link.appendChild(form([{ name: 'code', label: 'Code', code: true, value: waitingCode }], 'Continue',
    (values) => ask('POST', '/api/link/waiting', values),
    (answer, { inputs, message }) => {
      // Said back before it is let in, so a code for something else isn't approved by habit.
      const code = inputs.code.value;
      const confirm = h('div.buttons',
        h('button.primary', { async onclick() {
          const approved = await ask('POST', '/api/link/approve', { code });
          history.replaceState(null, '', location.pathname);
          if (approved.error) { message.className = 'message bad'; message.textContent = say(approved); confirm.remove(); return; }
          show(homeAgain, `“${answer.device}” is connected.`);
        } }, `Let “${answer.device}” In`),
        h('button', { onclick() { confirm.remove(); message.textContent = ''; } }, 'Cancel'));
      message.textContent = `“${answer.device}” is asking to use your library.`;
      link.appendChild(confirm);
    }));
  app.append(link);

  const devices = h('section', h('h2', 'Devices'), h('p', 'Everything signed in to your library. Removing one signs it out at once.'));
  for (const device of me.devices) {
    const isThis = device.id === user.deviceID;
    devices.appendChild(h('div.row',
      h('span.name', h('span', device.name, isThis ? h('span.tag', 'this browser') : null),
        h('small', `${device.kind === 'app' ? 'Connected' : 'Signed in'} ${when(device.createdAt)}, last used ${when(device.lastSeenAt)}`)),
      h('div.buttons',
        h('button.small', { async onclick() {
          const name = prompt('A name for this device', device.name);
          if (name === null) return;
          const answer = await ask('POST', '/api/devices/rename', { id: device.id, name });
          if (answer.error) alert(say(answer)); else show(homeAgain);
        } }, 'Rename'),
        isThis ? null : h('button.small.danger', { async onclick() {
          if (!confirm(`Remove “${device.name}”? It will have to be connected again.`)) return;
          await ask('POST', '/api/devices/remove', { id: device.id });
          show(homeAgain);
        } }, 'Remove'))));
  }
  app.append(devices);

  // The library as a file: in from another reader or an earlier RSSTube, out as a copy.
  const note = h('p.message');
  const pick = (accept, send) => h('input.hidden', { type: 'file', accept, async onchange(event) {
    const file = event.target.files[0];
    event.target.value = '';
    if (!file) return;
    note.className = 'message';
    note.textContent = 'Reading…';
    const answer = await send(await file.text());
    note.className = 'message' + (answer && answer.error ? ' bad' : '');
    note.textContent = answer && answer.error ? say(answer) : answer && answer.added !== undefined
      ? `${answer.added} channels added.` + (answer.skipped ? ` ${answer.skipped} entries weren't YouTube channels.` : '') : 'Library replaced.';
  } });
  const save = (name, text) => {
    const address = URL.createObjectURL(new Blob([text], { type: 'application/octet-stream' }));
    h('a', { href: address, download: name }).click();
    setTimeout(() => URL.revokeObjectURL(address), 1000);
  };
  const stamp = new Date().toISOString().slice(0, 10);
  const opml = pick('.opml,.xml,text/xml', (text) => library('importOPML', text));
  const backup = pick('.json,application/json', (text) => confirm('Replace your whole library with this file? Everything in it now is replaced.') ? library('importBackup', text) : { error: 'notAllowed' });
  app.append(h('section', h('h2', 'Library'),
    h('p', 'Channels come in from any reader\'s OPML file, into the profile this browser has open. The whole library goes out, and comes back, as one file.'),
    h('div.buttons',
      h('button', { onclick: () => opml.click() }, 'Import Channels (OPML)'),
      h('button', { async onclick() { const text = await library('exportOPML'); if (typeof text === 'string') save(`RSSTube-channels-${stamp}.opml`, text); } }, 'Export Channels'),
      h('button', { async onclick() { const text = await library('exportBackup'); if (typeof text === 'string') save(`RSSTube-library-${stamp}.json`, text); } }, 'Export Library'),
      h('button.danger', { onclick: () => backup.click() }, 'Replace Library…')),
    opml, backup, note));

  app.append(h('section', h('h2', 'Password'),
    form([{ name: 'current', label: 'Current password', type: 'password', autocomplete: 'current-password' }, { name: 'new', label: 'New password', type: 'password', autocomplete: 'new-password' }],
      'Change Password', (values) => ask('POST', '/api/me/password', values),
      (answer, { message, inputs }) => { inputs.current.value = ''; inputs.new.value = ''; message.textContent = 'Changed. Your other browsers were signed out.'; })));

  if (user.isAdmin) await usersSection(user);
}

async function usersSection(me) {
  const answer = await ask('GET', '/api/admin/users');
  if (answer.error) return;
  const section = h('section', h('h2', 'Users'), h('p', 'Each user has their own library and their own devices.'));
  const change = async (path, body, question) => {
    if (question && !confirm(question)) return;
    const result = await ask('POST', '/api/admin/users/' + path, body);
    if (result.error) alert(say(result)); else show(homeAgain);
  };
  for (const user of answer.users) {
    const isMe = user.id === me.id;
    section.appendChild(h('div.row',
      h('span.name', h('span', user.name, user.isAdmin ? h('span.tag', 'admin') : null, user.isDisabled ? h('span.tag', 'disabled') : null, isMe ? h('span.tag', 'you') : null),
        h('small', `${user.devices} device${user.devices === 1 ? '' : 's'}, since ${when(user.createdAt)}`)),
      h('div.buttons',
        h('button.small', { onclick() { const name = prompt('Name', user.name); if (name !== null) change('rename', { id: user.id, name }); } }, 'Rename'),
        isMe ? null : h('button.small', { onclick() {
          const password = prompt(`A new password for ${user.name}. Their browsers will be signed out.`);
          if (password !== null) change('password', { id: user.id, password });
        } }, 'Set Password'),
        h('button.small', { onclick: () => change('admin', { id: user.id, isAdmin: !user.isAdmin }) }, user.isAdmin ? 'Remove Admin' : 'Make Admin'),
        isMe ? null : h('button.small', { onclick: () => change('disabled', { id: user.id, isDisabled: !user.isDisabled },
          user.isDisabled ? null : `Disable ${user.name}? They can't sign in and their devices stop working. Their library is kept.`) }, user.isDisabled ? 'Enable' : 'Disable'),
        isMe ? null : h('button.small.danger', { onclick: () => change('delete', { id: user.id },
          `Delete ${user.name}, with their library and devices? This can't be undone.`) }, 'Delete'))));
  }
  section.appendChild(h('h2', 'Add a user'));
  section.appendChild(form([{ name: 'name', label: 'Name' }, { name: 'password', label: 'Password', type: 'password', autocomplete: 'new-password' }],
    'Add User', (values) => ask('POST', '/api/admin/users/create', values), () => show(homeAgain)));
  app.append(section);
}

// The home page read again, after something changed; `said` is shown on top.
async function homeAgain(said) {
  const me = await ask('GET', '/api/me');
  if (me.error) { show(signInPage); return; }
  if (said) app.append(h('section', h('p.message', said)));
  await homePage(me);
}

async function start() {
  const status = await ask('GET', '/api/status');
  if (status.error) { app.replaceChildren(h('h1', 'RSSTube Server'), h('section', h('p.message.bad', 'The server isn\'t answering. Reload in a moment.'))); return; }
  if (status.needsSetup) { show(setupPage); return; }
  show(homeAgain);
}

// A QR code scanned while the page is already open only changes what follows the #.
window.addEventListener('hashchange', () => { if (/^#link=/.test(location.hash)) start(); });

start();
