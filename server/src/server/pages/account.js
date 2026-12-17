// Settings in the browser: the open profile's settings, letting a TV or an app in,
// this user's devices, the library as a file, the password, for an admin the other
// users, and what this server is (for an admin, whether a newer one is out).

import { h, t, icon, ask, library, say, when, plural, sentences, profileAvatar } from './base.js';
import { confirm, prompt } from './dialogs.js';
import { listRows, playerRows, toggle } from './profiles.js';
import * as updates from './updates.js';
import * as media from './media.js';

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

// Settings is a list of places, in the iPhone app's groups, each with its state on the
// row; what there is to set is one page down (#settings/<place>).
// Draws it, or one of its places, into `container`. `again(said)` draws it afresh, `said`
// on top; `signOut()` leaves; `redrawSide()` draws the side menu again.
export async function draw(container, { place = '', said = null, again, signOut, redrawSide = () => {} }) {
  const me = await ask('GET', '/api/me');
  if (me.error) return;
  const user = me.user;
  // The downloader is a device too, but not a person's: it is in Downloads.
  const devices = me.devices.filter((device) => device.kind !== 'worker');
  const state = await library('state');
  if (!state || state.error) return;
  const profile = state.profile, name = profile.name || t('My Profile');
  const message = said ? h('section', h('p.message', said)) : null;
  const ofProfile = h('p.under', t('These settings are the profile\'s, so the TV and the apps use them too.'));

  // [its title, what is on it], by what follows settings/ in the address.
  const places = {
    lists: [t('Videos & Lists'), () => [h('section', listRows(profile, true)), ofProfile]],
    player: [t('Player'), () => [h('section', playerRows(profile)), ofProfile]],
    files: [t('Import & Export'), () => filesSection()],
    devices: [t('Devices'), () => devicesSections(devices, user.deviceID, again)],
    password: [t('Password'), () => h('section', form([{ name: 'current', label: t('Current password'), type: 'password', autocomplete: 'current-password' }, { name: 'new', label: t('New password'), type: 'password', autocomplete: 'new-password' }],
      t('Change Password'), (values) => ask('POST', '/api/me/password', values),
      (answer, form_) => { form_.inputs.current.value = ''; form_.inputs.new.value = ''; form_.message.textContent = t('Changed. Your other browsers were signed out.'); }))],
    about: [t('About'), () => aboutSections(user, redrawSide)],
    ...(user.isAdmin ? { downloads: [t('Downloads'), () => media.settings(again)], users: [t('Users'), () => usersSection(user, again)] } : {})
  };
  const open = places[place];
  if (open) {
    const parts = await open[1]();
    container.replaceChildren(h('div.settings', h('header.content-head', h('div.titles',
      h('a.back', { href: '#settings' }, icon('chevron'), t('Settings')), h('h1', open[0]))), message, parts));
    return;
  }

  const row = (iconName, label, address, value = null, leading = null) => h('a.place', { href: '#' + address }, leading || icon(iconName), h('span.name', label), value === null ? null : h('span.value', String(value)), icon('chevron'));
  const group = (title, ...rows) => [h('h2.group-title', title), h('section.places', rows)];
  const [channels, downloads, users] = await Promise.all([library('channels'), user.isAdmin ? ask('GET', '/api/admin/downloads') : null, user.isAdmin ? ask('GET', '/api/admin/users') : null]);
  const busy = media.sideLine(state);
  container.replaceChildren(h('div.settings',
    h('header.content-head', h('div.titles', h('h1', t('Settings'))), h('div.tools', h('button.chip', { type: 'button', onclick: signOut }, t('Sign Out')))), message,
    h('section.places', h('a.place.profile', { href: '#profiles' }, profileAvatar(profile, profile.name || 'R'),
      h('span.name', h('span', name, profile.isKid ? h('span.tag', t('kid')) : null), h('small', plural(state.profiles.length, '{n} profile', '{n} profiles'))), icon('chevron'))),
    group(t('Library'), row('user', t('Channels'), 'channels', Array.isArray(channels) && channels.length ? channels.length : null),
      row('external', t('Import & Export'), 'settings/files'),
      state.mayDownload ? row('server', t('Activity'), 'activity', busy ? `${busy.label} · ${busy.number}` : null) : null),
    group(t('Watching'), row('playlist', t('Videos & Lists'), 'settings/lists', profile.settings.hideShorts ? t('Shorts hidden') : null), row('play', t('Player'), 'settings/player')),
    h('p.under', t('Library and Watching belong to {name}. Each profile has its own.', { name })),
    group(t('Signed in as {name}', { name: user.name }), row('link', t('Devices'), 'settings/devices', devices.length), row('lock', t('Password'), 'settings/password')),
    user.isAdmin ? group(t('This Server'), row('download', t('Downloads'), 'settings/downloads', downloads && !downloads.error ? (downloads.on ? t('On') : t('Off')) : null),
      row('user', t('Users'), 'settings/users', users && users.users ? users.users.length : null)) : null,
    group(t('About'), row('info', t('About RSSTube Server'), 'settings/about'))));
}

// This user's devices, and letting one in with the code it shows.
function devicesSections(devicesOf, deviceID, again) {
  // A TV or an app shows a code (or a QR code that opens this page with it).
  const waitingCode = (location.hash.match(/^#link=([A-Za-z0-9-]{4,12})$/) || [])[1] || '';
  const link = h('details.by-code', { open: !!waitingCode }, h('summary', t('Connect with a Code')),
    h('p', t('On the TV, open Settings, Library Storage, RSSTube Server and choose Use a Code Instead. It shows a code: type it here.')));
  link.appendChild(form([{ name: 'code', label: t('Code'), code: true, value: waitingCode }], t('Continue'),
    (values) => ask('POST', '/api/link/waiting', values),
    (answer, { inputs, message }) => {
      // Said back before it is let in, so a code for something else isn't approved by habit.
      const code = inputs.code.value;
      const buttons = h('div.buttons',
        h('button.primary', { type: 'button', async onclick() {
          const approved = await ask('POST', '/api/link/approve', { code });
          history.replaceState(null, '', location.pathname + '#settings/devices');
          if (approved.error) { message.className = 'message bad'; message.textContent = say(approved); buttons.remove(); return; }
          again(t('“{name}” is connected.', { name: answer.device }));
        } }, t('Let “{name}” In', { name: answer.device })),
        h('button', { type: 'button', onclick() { buttons.remove(); message.textContent = ''; } }, t('Cancel')));
      message.textContent = t('“{name}” is asking to use your library.', { name: answer.device });
      link.appendChild(buttons);
    }));

  const devices = h('section', h('p', t('Everything signed in to your library. Removing one signs it out at once.')));
  for (const device of devicesOf) {
    const isThis = device.id === deviceID;
    devices.appendChild(h('div.row',
      h('span.name', h('span', device.name, isThis ? h('span.tag', t('this browser')) : null),
        h('small', device.kind !== 'browser' ? t('Connected {since}, last used {last}', { since: when(device.createdAt), last: when(device.lastSeenAt) })
          : t('Signed in {since}, last used {last}', { since: when(device.createdAt), last: when(device.lastSeenAt) }))),
      h('div.buttons',
        h('button.small', { type: 'button', async onclick() {
          const name = await prompt({ title: t('Rename Device'), value: device.name, ok: t('Rename'),
            check: async (value) => { const answer = await ask('POST', '/api/devices/rename', { id: device.id, name: value }); return answer.error ? say(answer) : null; } });
          if (name !== null) again();
        } }, t('Rename')),
        isThis ? null : h('button.small.danger', { type: 'button', async onclick() {
          if (!(await confirm({ title: t('Remove “{name}”?', { name: device.name }), message: t('It will have to be connected again.'), ok: t('Remove'), danger: true }))) return;
          await ask('POST', '/api/devices/remove', { id: device.id });
          again();
        } }, t('Remove')))));
  }
  return [devices, h('section', link)];
}

// The library as a file: in from another reader or an earlier RSSTube, out as a copy.
function filesSection() {
  const note = h('p.message', { role: 'status' });
  const pick = (accept, send) => h('input.hidden', { type: 'file', accept, async onchange(event) {
    const file = event.target.files[0];
    event.target.value = '';
    if (!file) return;
    note.className = 'message';
    note.textContent = t('Reading…');
    const answer = await send(await file.text());
    if (answer === null) { note.textContent = ''; return; }
    note.className = 'message' + (answer && answer.error ? ' bad' : '');
    note.textContent = answer && answer.error ? say(answer) : answer && answer.added !== undefined
      ? sentences(plural(answer.added, '{n} channel added.', '{n} channels added.'),
        answer.skipped ? plural(answer.skipped, '{n} entry wasn\'t a YouTube channel.', '{n} entries weren\'t YouTube channels.') : null) : t('Library replaced.');
  } });
  const save = (name, text) => {
    const address = URL.createObjectURL(new Blob([text], { type: 'application/octet-stream' }));
    h('a', { href: address, download: name }).click();
    setTimeout(() => URL.revokeObjectURL(address), 1000);
  };
  const stamp = new Date().toISOString().slice(0, 10);
  const opml = pick('.opml,.xml,text/xml', (text) => library('importOPML', text));
  const backup = pick('.json,application/json', async (text) => ((await confirm({ title: t('Replace your whole library?'), message: t('Everything in it now is replaced by this file.'), ok: t('Replace Library'), danger: true }))
    ? library('importBackup', text) : null));
  return h('section',
    h('p', t('Channels come in from any reader\'s OPML file, into the profile this browser has open. The whole library goes out, and comes back, as one file.')),
    h('div.buttons',
      h('button', { type: 'button', onclick: () => opml.click() }, t('Import Channels (OPML)')),
      h('button', { type: 'button', async onclick() { const text = await library('exportOPML'); if (typeof text === 'string') save(`RSSTube-channels-${stamp}.opml`, text); } }, t('Export Channels')),
      h('button', { type: 'button', async onclick() { const text = await library('exportBackup'); if (typeof text === 'string') save(`RSSTube-library-${stamp}.json`, text); } }, t('Export Library')),
      h('button.danger', { type: 'button', onclick: () => backup.click() }, t('Replace Library…'))),
    opml, backup, note);
}

async function aboutSections(user, redrawSide) {
  const status = await ask('GET', '/api/status');
  return [
    h('section', h('p', `RSSTube Server${status && status.version ? ' ' + status.version : ''}`), user.isAdmin ? updateRows(redrawSide) : null),
    h('section', h('p', t('RSSTube has no account with anyone. This server talks only to YouTube, to lrclib.net for a profile that turned on Lyrics from LRCLIB, and to GitHub for the newest version\'s number unless an admin turns that off. In a browser the player is YouTube\'s own, so a browser\'s ad blocker is what keeps the ads out.')),
      h('p', t('Not affiliated with or endorsed by YouTube or Google. Contact: niko@myhappy.work')))
  ];
}

// For an admin: whether a newer server is out, and the switch that stops looking.
// Drawn at once and filled in when the server has answered: it may ask GitHub first.
function updateRows(redrawSide) {
  const rows = h('div');
  const fill = (known) => {
    if (!known) { rows.replaceChildren(h('div.row', h('span.name', h('span', t('New versions')), h('small', t('Couldn\'t ask the server.'))))); return; }
    const available = known.available;
    const said = !known.checks ? t('Not looked for.') : available ? sentences(t('Version {version} is available.', { version: available.version }), t('Update it where the server was installed.'))
      : known.checked ? t('This is the newest version.') : t('GitHub didn\'t answer. The server asks again later.');
    rows.replaceChildren(
      h('div.row', h('span.name', h('span', t('New versions')), h('small', said)),
        available ? h('div.buttons', h('button.small', { type: 'button', onclick: () => updates.show(() => { fill(known); redrawSide(); }) }, t('What\'s New'))) : null),
      toggle(t('Look for New Versions'), t('About once a day, while an admin uses this page, the server asks GitHub which version is the newest. Nothing about you or your library is sent.'), known.checks,
        async (on) => { const next = await updates.setChecks(on); if (next) { fill(next); redrawSide(); } return !!next; }));
  };
  rows.replaceChildren(h('div.row', h('span.name', h('span', t('New versions')), h('small', t('Looking…')))));
  updates.load().then(fill);
  return rows;
}

async function usersSection(me, again) {
  const answer = await ask('GET', '/api/admin/users');
  if (answer.error) return null;
  const section = h('section', h('p', t('Each user has their own library and their own devices.')));
  const change = async (path, body, question) => {
    if (question && !(await confirm(question))) return;
    const result = await ask('POST', '/api/admin/users/' + path, body);
    if (result.error) await confirm({ title: t('That didn\'t work'), message: say(result) }); else again();
  };
  for (const user of answer.users) {
    const isMe = user.id === me.id;
    section.appendChild(h('div.row',
      h('span.name', h('span', user.name, user.isAdmin ? h('span.tag', t('admin')) : null, user.isDisabled ? h('span.tag', t('disabled')) : null, isMe ? h('span.tag', t('you')) : null),
        h('small', plural(user.devices, '{n} device, since {date}', '{n} devices, since {date}', { date: when(user.createdAt) }))),
      h('div.buttons',
        h('button.small', { type: 'button', async onclick() {
          const name = await prompt({ title: t('Rename User'), value: user.name, ok: t('Rename') });
          if (name !== null) change('rename', { id: user.id, name });
        } }, t('Rename')),
        isMe ? null : h('button.small', { type: 'button', async onclick() {
          const password = await prompt({ title: t('New Password for {name}', { name: user.name }), message: t('Their browsers will be signed out.'), type: 'password', ok: t('Set Password') });
          if (password !== null) change('password', { id: user.id, password });
        } }, t('Set Password')),
        h('button.small', { type: 'button', onclick: () => change('admin', { id: user.id, isAdmin: !user.isAdmin }) }, user.isAdmin ? t('Remove Admin') : t('Make Admin')),
        h('button.small', { type: 'button', onclick: () => change('downloads', { id: user.id, mayDownload: !user.mayDownload }) }, user.mayDownload ? t('Stop Downloads') : t('Allow Downloads')),
        isMe ? null : h('button.small', { type: 'button', onclick: () => change('disabled', { id: user.id, isDisabled: !user.isDisabled },
          user.isDisabled ? null : { title: t('Disable {name}?', { name: user.name }), message: t('They can\'t sign in and their devices stop working. Their library is kept.'), ok: t('Disable'), danger: true }) }, user.isDisabled ? t('Enable') : t('Disable')),
        isMe ? null : h('button.small.danger', { type: 'button', onclick: () => change('delete', { id: user.id },
          { title: t('Delete {name}?', { name: user.name }), message: t('Their library and devices go too. This can\'t be undone.'), ok: t('Delete'), danger: true }) }, t('Delete')))));
  }
  section.appendChild(h('h2', t('Add a user')));
  section.appendChild(form([{ name: 'name', label: t('Name') }, { name: 'password', label: t('Password'), type: 'password', autocomplete: 'new-password' }],
    t('Add User'), (values) => ask('POST', '/api/admin/users/create', values), () => again()));
  return section;
}
