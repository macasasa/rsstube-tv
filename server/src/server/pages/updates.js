// A newer RSSTube Server, said quietly to an admin: a line in the side menu until
// it is waved away, and always in Settings. The server never updates itself; what
// installed it does (on TrueNAS, the Apps page). The server decides everything
// here: whether to look, what is newer, what was waved away.

import { h, t, ask } from './base.js';
import { modal } from './dialogs.js';

let known = null;  // the server's answer, for an admin; null for anyone else

// Asks the server. It asks GitHub at most once a day, so this may take a moment
// the first time: nothing waits for it.
export async function load() {
  const answer = await ask('GET', '/api/admin/update');
  known = answer && !answer.error ? answer : null;
  return known;
}

export function forget() { known = null; }

// What the side menu points at: a newer version nobody has waved away.
export const toTell = () => (known && known.available && !known.dismissed ? known.available : null);

// What is new, and where to update. `changed()` runs after it was waved away.
export async function show(changed = () => {}) {
  if (!known || !known.available) return;
  const { version, notes } = known.available;
  const hide = await modal('ask', (close) => [
    h('h2', t('RSSTube Server {version} is available', { version })),
    h('p', t('This server runs {version}. Update it where it was installed: on TrueNAS, open Apps and choose Update.', { version: known.version })),
    notes ? h('h3', t('What\'s New')) : null,
    notes ? h('p.notes', notes) : null,
    h('div.buttons.end',
      known.dismissed ? null : h('button.quiet', { type: 'button', onclick: () => close(true) }, t('Don\'t Show Again')),
      h('button.primary', { type: 'button', autofocus: true, onclick: () => close(false) }, t('OK')))
  ]);
  if (hide !== true) return;
  const answer = await ask('POST', '/api/admin/update/dismiss', { version });
  if (answer && !answer.error) { known.dismissed = true; changed(); }
}

// Turns looking for new versions on or off; answers how things stand after, or
// null when it didn't take.
export async function setChecks(on) {
  const answer = await ask('POST', '/api/admin/update/check', { on });
  if (!answer || answer.error) return null;
  return load();
}
