// Settings in the browser: the open profile's settings, letting a TV or an app in,
// this user's devices, the library as a file, the password, for an admin the other
// users, and what this server is (for an admin, whether a newer one is out).

import { h, ask, library, say, when, count, avatar } from './base.js';
import { confirm, prompt } from './dialogs.js';
import { settingsRows, toggle } from './profiles.js';
import * as updates from './updates.js';

// A form: fields by name, one button, and a line that says how it went.
// `send(values)` returns the server's answer; `then(answer)` runs when it worked.
export function form(fields, button, send, then) {
  const inputs = {};
  const message = h('p.message', { role: 'status' });
  const submit = h('button.primary', { type: 'submit' }, button);
  const element = h('form.fields', { async onsubmit(event) {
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
  for (const field of fields) {
    inputs[field.name] = h('input' + (field.code ? '.code' : ''), { type: field.type || 'text', name: field.name, value: field.value || '',
      autocomplete: field.autocomplete || 'off', autocapitalize: 'off', spellcheck: false, required: true });
    element.appendChild(h('label', field.label, inputs[field.name]));
  }
  element.append(submit, message);
  return element;
}

// Draws Settings into `container`. `again(said)` draws it afresh, `said` on top;
// `signOut()` leaves; `redrawSide()` draws the side menu again.
export async function draw(container, { said = null, again, signOut, redrawSide = () => {} }) {
  const me = await ask('GET', '/api/me');
  if (me.error) return;
  const user = me.user;
  const page = h('div.settings');
  page.append(h('header.content-head', h('div.titles', h('h1', 'Settings'),
    h('p', h('span', `Signed in as ${user.name}`), user.isAdmin ? h('span.tag', 'admin') : null)),
  h('div.tools', h('button.chip', { type: 'button', onclick: signOut }, 'Sign Out'))));
  if (said) page.append(h('section', h('p.message', said)));

  // The open profile's own settings: the same on the TV and every other device.
  const state = await library('state');
  if (state && !state.error) {
    const profile = state.profile;
    page.append(h('section', h('h2', 'Profile'),
      h('div.row.head', h('span.name.with-avatar', avatar(profile.name || 'My Profile', profile.id),
        h('span', h('span', profile.name || 'My Profile', profile.isKid ? h('span.tag', 'kid') : null),
          h('small', 'These settings are the profile\'s, so the TV and the apps use them too.'))),
      h('div.buttons', h('button.small', { type: 'button', onclick: () => { location.hash = 'profiles'; } }, 'All Profiles'))),
      settingsRows(profile, true)));
  }

  // A TV or an app shows a code (or a QR code that opens this page with it).
  const waitingCode = (location.hash.match(/^#link=([A-Za-z0-9-]{4,12})$/) || [])[1] || '';
  const link = h('section', h('h2', 'Let a device in'),
    h('p', 'On the TV or in the app, choose Connect to a Server. It shows a code: type it here. The device then stays connected until you remove it below.'));
  link.appendChild(form([{ name: 'code', label: 'Code', code: true, value: waitingCode }], 'Continue',
    (values) => ask('POST', '/api/link/waiting', values),
    (answer, { inputs, message }) => {
      // Said back before it is let in, so a code for something else isn't approved by habit.
      const code = inputs.code.value;
      const buttons = h('div.buttons',
        h('button.primary', { type: 'button', async onclick() {
          const approved = await ask('POST', '/api/link/approve', { code });
          history.replaceState(null, '', location.pathname + '#settings');
          if (approved.error) { message.className = 'message bad'; message.textContent = say(approved); buttons.remove(); return; }
          again(`“${answer.device}” is connected.`);
        } }, `Let “${answer.device}” In`),
        h('button', { type: 'button', onclick() { buttons.remove(); message.textContent = ''; } }, 'Cancel'));
      message.textContent = `“${answer.device}” is asking to use your library.`;
      link.appendChild(buttons);
    }));
  page.append(link);

  const devices = h('section', h('h2', 'Devices'), h('p', 'Everything signed in to your library. Removing one signs it out at once.'));
  for (const device of me.devices) {
    const isThis = device.id === user.deviceID;
    devices.appendChild(h('div.row',
      h('span.name', h('span', device.name, isThis ? h('span.tag', 'this browser') : null),
        h('small', `${device.kind === 'app' ? 'Connected' : 'Signed in'} ${when(device.createdAt)}, last used ${when(device.lastSeenAt)}`)),
      h('div.buttons',
        h('button.small', { type: 'button', async onclick() {
          const name = await prompt({ title: 'Rename Device', value: device.name, ok: 'Rename',
            check: async (value) => { const answer = await ask('POST', '/api/devices/rename', { id: device.id, name: value }); return answer.error ? say(answer) : null; } });
          if (name !== null) again();
        } }, 'Rename'),
        isThis ? null : h('button.small.danger', { type: 'button', async onclick() {
          if (!(await confirm({ title: `Remove “${device.name}”?`, message: 'It will have to be connected again.', ok: 'Remove', danger: true }))) return;
          await ask('POST', '/api/devices/remove', { id: device.id });
          again();
        } }, 'Remove'))));
  }
  page.append(devices);

  // The library as a file: in from another reader or an earlier RSSTube, out as a copy.
  const note = h('p.message', { role: 'status' });
  const pick = (accept, send) => h('input.hidden', { type: 'file', accept, async onchange(event) {
    const file = event.target.files[0];
    event.target.value = '';
    if (!file) return;
    note.className = 'message';
    note.textContent = 'Reading…';
    const answer = await send(await file.text());
    if (answer === null) { note.textContent = ''; return; }
    note.className = 'message' + (answer && answer.error ? ' bad' : '');
    note.textContent = answer && answer.error ? say(answer) : answer && answer.added !== undefined
      ? `${count(answer.added, 'channel', 'channels')} added.` + (answer.skipped ? ` ${answer.skipped} entries weren't YouTube channels.` : '') : 'Library replaced.';
  } });
  const save = (name, text) => {
    const address = URL.createObjectURL(new Blob([text], { type: 'application/octet-stream' }));
    h('a', { href: address, download: name }).click();
    setTimeout(() => URL.revokeObjectURL(address), 1000);
  };
  const stamp = new Date().toISOString().slice(0, 10);
  const opml = pick('.opml,.xml,text/xml', (text) => library('importOPML', text));
  const backup = pick('.json,application/json', async (text) => ((await confirm({ title: 'Replace your whole library?', message: 'Everything in it now is replaced by this file.', ok: 'Replace Library', danger: true }))
    ? library('importBackup', text) : null));
  page.append(h('section', h('h2', 'Library'),
    h('p', 'Channels come in from any reader\'s OPML file, into the profile this browser has open. The whole library goes out, and comes back, as one file.'),
    h('div.buttons',
      h('button', { type: 'button', onclick: () => opml.click() }, 'Import Channels (OPML)'),
      h('button', { type: 'button', async onclick() { const text = await library('exportOPML'); if (typeof text === 'string') save(`RSSTube-channels-${stamp}.opml`, text); } }, 'Export Channels'),
      h('button', { type: 'button', async onclick() { const text = await library('exportBackup'); if (typeof text === 'string') save(`RSSTube-library-${stamp}.json`, text); } }, 'Export Library'),
      h('button.danger', { type: 'button', onclick: () => backup.click() }, 'Replace Library…')),
    opml, backup, note));

  page.append(h('section', h('h2', 'Password'),
    form([{ name: 'current', label: 'Current password', type: 'password', autocomplete: 'current-password' }, { name: 'new', label: 'New password', type: 'password', autocomplete: 'new-password' }],
      'Change Password', (values) => ask('POST', '/api/me/password', values),
      (answer, { message, inputs }) => { inputs.current.value = ''; inputs.new.value = ''; message.textContent = 'Changed. Your other browsers were signed out.'; })));

  if (user.isAdmin) {
    const users = await usersSection(user, again);
    if (users) page.append(users);
  }

  const status = await ask('GET', '/api/status');
  page.append(h('section', h('h2', 'About'),
    h('p', 'RSSTube has no account with anyone. This server talks only to YouTube, to lrclib.net for a profile that turned on Lyrics from LRCLIB, and to GitHub for the newest version\'s number unless an admin turns that off. In a browser the player is YouTube\'s own, so a browser\'s ad blocker is what keeps the ads out.'),
    h('p', `RSSTube Server${status && status.version ? ' ' + status.version : ''}. Not affiliated with or endorsed by YouTube or Google. Contact: niko@myhappy.work`),
    user.isAdmin ? updateRows(redrawSide) : null));
  container.replaceChildren(page);
}

// For an admin: whether a newer server is out, and the switch that stops looking.
// Drawn at once and filled in when the server has answered: it may ask GitHub first.
function updateRows(redrawSide) {
  const rows = h('div');
  const fill = (known) => {
    if (!known) { rows.replaceChildren(h('div.row', h('span.name', h('span', 'New versions'), h('small', 'Couldn\'t ask the server.')))); return; }
    const available = known.available;
    const said = !known.checks ? 'Not looked for.' : available ? `Version ${available.version} is available. Update it where the server was installed.`
      : known.checked ? 'This is the newest version.' : 'GitHub didn\'t answer. The server asks again later.';
    rows.replaceChildren(
      h('div.row', h('span.name', h('span', 'New versions'), h('small', said)),
        available ? h('div.buttons', h('button.small', { type: 'button', onclick: () => updates.show(() => { fill(known); redrawSide(); }) }, 'What\'s New')) : null),
      toggle('Look for New Versions', 'About once a day, while an admin uses this page, the server asks GitHub which version is the newest. Nothing about you or your library is sent.', known.checks,
        async (on) => { const next = await updates.setChecks(on); if (next) { fill(next); redrawSide(); } return !!next; }));
  };
  rows.replaceChildren(h('div.row', h('span.name', h('span', 'New versions'), h('small', 'Looking…'))));
  updates.load().then(fill);
  return rows;
}

async function usersSection(me, again) {
  const answer = await ask('GET', '/api/admin/users');
  if (answer.error) return null;
  const section = h('section', h('h2', 'Users'), h('p', 'Each user has their own library and their own devices.'));
  const change = async (path, body, question) => {
    if (question && !(await confirm(question))) return;
    const result = await ask('POST', '/api/admin/users/' + path, body);
    if (result.error) await confirm({ title: 'That didn\'t work', message: say(result) }); else again();
  };
  for (const user of answer.users) {
    const isMe = user.id === me.id;
    section.appendChild(h('div.row',
      h('span.name', h('span', user.name, user.isAdmin ? h('span.tag', 'admin') : null, user.isDisabled ? h('span.tag', 'disabled') : null, isMe ? h('span.tag', 'you') : null),
        h('small', `${count(user.devices, 'device', 'devices')}, since ${when(user.createdAt)}`)),
      h('div.buttons',
        h('button.small', { type: 'button', async onclick() {
          const name = await prompt({ title: 'Rename User', value: user.name, ok: 'Rename' });
          if (name !== null) change('rename', { id: user.id, name });
        } }, 'Rename'),
        isMe ? null : h('button.small', { type: 'button', async onclick() {
          const password = await prompt({ title: `New Password for ${user.name}`, message: 'Their browsers will be signed out.', type: 'password', ok: 'Set Password' });
          if (password !== null) change('password', { id: user.id, password });
        } }, 'Set Password'),
        h('button.small', { type: 'button', onclick: () => change('admin', { id: user.id, isAdmin: !user.isAdmin }) }, user.isAdmin ? 'Remove Admin' : 'Make Admin'),
        isMe ? null : h('button.small', { type: 'button', onclick: () => change('disabled', { id: user.id, isDisabled: !user.isDisabled },
          user.isDisabled ? null : { title: `Disable ${user.name}?`, message: 'They can\'t sign in and their devices stop working. Their library is kept.', ok: 'Disable', danger: true }) }, user.isDisabled ? 'Enable' : 'Disable'),
        isMe ? null : h('button.small.danger', { type: 'button', onclick: () => change('delete', { id: user.id },
          { title: `Delete ${user.name}?`, message: 'Their library and devices go too. This can\'t be undone.', ok: 'Delete', danger: true }) }, 'Delete'))));
  }
  section.appendChild(h('h2', 'Add a user'));
  section.appendChild(form([{ name: 'name', label: 'Name' }, { name: 'password', label: 'Password', type: 'password', autocomplete: 'new-password' }],
    'Add User', (values) => ask('POST', '/api/admin/users/create', values), () => again()));
  return section;
}
