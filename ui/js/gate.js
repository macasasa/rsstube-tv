// Kid mode's lock. In a kid profile everything that changes the library or leads to
// Settings asks a parent first. The aim: a wall for a child, easy for a parent.
//
// Two levels. A sum keeps young children out; an older child can do it. So once a
// parent PIN is set, the kid-mode settings themselves (the PIN, the Kid Profile
// switch) open only with the PIN, never with the sum.

import { t, library, app } from './base.js';
import { numberPad, toast } from './dialogs.js';
import { onActivity } from './nav.js';

// An unlocked kid profile locks again after this long without any input.
const IDLE_LIMIT = 2 * 60 * 1000;

let state = null;      // the app's state: the open profile and its settings
let unlocked = false;
let lastInput = Date.now();
let changed = () => {};

export function setState(next, onChange) {
  // Another profile, or the kid switch flipped: locked again.
  if (!state || state.profile.id !== next.profile.id || state.profile.isKid !== next.profile.isKid) unlocked = false;
  state = next;
  if (onChange) changed = onChange;
}

export const isKid = () => !!state && state.profile.isKid;
export const isUnlocked = () => isKid() && unlocked;
// Whether the library can be changed in place: always, except in a locked kid profile.
export const allowsChanges = () => !isKid() || unlocked;

export function lock() {
  if (!unlocked) return;
  unlocked = false;
  changed();
}

onActivity(() => { lastInput = Date.now(); });
setInterval(() => {
  if (unlocked && Date.now() - lastInput > IDLE_LIMIT) { lock(); toast(t('Locked again.')); }
}, 5000);
// Leaving the app's window locks it too.
window.addEventListener('blur', () => lock());

async function askSum() {
  let current = await app('mathQuestion');
  const text = () => `${current.a} × ${current.b} = ?`;
  return numberPad({
    title: t('Ask a Parent'), message: text(),
    check: (digits) => Number(digits) === current.answer,
    // A wrong answer gets a new sum, so it can't be worked out by trying.
    renew: async () => { current = await app('mathQuestion'); return text(); }
  });
}

function askPIN(profileID, extra = null) {
  return numberPad({
    title: t('Parent PIN'), message: t('Enter the PIN to continue.'), length: { min: 4, max: 6 },
    check: (digits) => library('checkPIN', digits, profileID), extra
  });
}

// Resolves true once a parent has let this through. `strong` is for the kid-mode
// settings: with a PIN set, only the PIN opens them.
export async function requireParent({ strong = false } = {}) {
  if (!isKid()) return true;
  if (unlocked && !strong) return true;
  const hasPIN = state.profile.hasPIN;
  let passed;
  if (hasPIN && strong) {
    passed = await askPIN(state.profile.id);
  } else if (hasPIN) {
    // The PIN first; the sum is the other way in for ordinary things.
    passed = await askPIN(state.profile.id, { label: t('Use a Sum Instead'), value: 'sum' });
    if (passed === 'sum') passed = await askSum();
  } else {
    passed = await askSum();
  }
  if (passed !== true) return false;
  unlocked = true;
  lastInput = Date.now();
  changed();
  return true;
}

// The same question for another profile's PIN, from the parent's own profile.
export const askProfilePIN = (profileID) => askPIN(profileID);
