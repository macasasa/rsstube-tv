// Kid mode's lock, as on the TV: in a kid profile everything that changes the
// library, switches profile or opens Settings asks a parent first. A sum keeps young
// children out; with a parent PIN set, the PIN comes first. The PIN is checked by
// the server (which waits after a few wrong ones) and never comes to the page.

import { library, rule, t } from './base.js';
import { prompt, toast } from './dialogs.js';

// An unlocked kid profile locks again after this long without any input.
const IDLE_LIMIT = 2 * 60 * 1000;

let profile = null;
let unlocked = false;
let lastInput = Date.now();
let changed = () => {};

export function setProfile(next, onChange) {
  // Another profile, or the kid switch flipped: locked again.
  if (!profile || profile.id !== next.id || profile.isKid !== next.isKid) unlocked = false;
  profile = next;
  if (onChange) changed = onChange;
}

export const isKid = () => !!profile && profile.isKid;
export const isUnlocked = () => isKid() && unlocked;
// Whether the library can be changed in place: always, except in a locked kid profile.
export const allowsChanges = () => !isKid() || unlocked;

export function lock() {
  if (!unlocked) return;
  unlocked = false;
  changed();
}

for (const name of ['pointerdown', 'keydown']) window.addEventListener(name, () => { lastInput = Date.now(); }, { capture: true });
setInterval(() => {
  if (unlocked && Date.now() - lastInput > IDLE_LIMIT) { lock(); toast(t('Locked again.')); }
}, 5000);
// Leaving the tab locks it too.
document.addEventListener('visibilitychange', () => { if (document.hidden) lock(); });

async function askSum() {
  for (;;) {
    const question = await rule('mathQuestion');
    if (!question || question.error) return false;
    const answer = await prompt({ title: t('Ask a Parent'), message: `${question.a} × ${question.b} = ?`, ok: t('Unlock'), inputmode: 'numeric' });
    if (answer === null) return false;
    if (Number(answer.trim()) === question.answer) return true;
    // A wrong answer gets a new sum, so it can't be worked out by trying.
    toast(t('Not quite. Here is another.'));
  }
}

function askPIN(profileID, withSum) {
  return prompt({ title: t('Parent PIN'), message: t('Enter the PIN to continue.'), type: 'password', inputmode: 'numeric', ok: t('Unlock'),
    extra: withSum ? { label: t('Use a Sum Instead'), value: 'sum' } : null,
    check: async (digits) => ((await library('checkPIN', digits.trim(), profileID)) === true ? null : t('That isn\'t the PIN.')) });
}

// Another profile's PIN, asked before its kid-mode settings change from here.
export const askProfilePIN = async (profileID) => (await askPIN(profileID, false)) !== null;

// Resolves true once a parent has let this through. `strong` is for the kid-mode
// settings: with a PIN set, only the PIN opens them, even when already unlocked.
export async function requireParent({ strong = false } = {}) {
  if (!isKid()) return true;
  if (unlocked && !strong) return true;
  let passed;
  if (profile.hasPIN && strong) {
    passed = (await askPIN(profile.id, false)) !== null;
  } else if (profile.hasPIN) {
    const answer = await askPIN(profile.id, true);
    passed = answer && answer.extra === 'sum' ? await askSum() : answer !== null;
  } else {
    passed = unlocked || await askSum();
  }
  if (!passed) return false;
  if (!unlocked) { unlocked = true; changed(); }
  lastInput = Date.now();
  return true;
}
