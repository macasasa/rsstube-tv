// A newer RSSTube, said quietly: a line in the side menu (never in a kid profile)
// and a row in Settings. The person chooses when: the app downloads it, checks it,
// and starts again as the new version (app/updater.js decides all of that).

import { h, button, t, app } from './base.js';
import { open, menu, alert, toast } from './dialogs.js';

let status = null;
let told = null;          // what the side menu shows now, to redraw it only when that changes
let watching = () => {};  // the progress panel, while it is up

export async function start(onChange) {
  status = await app('updateStatus');
  told = key();
  window.host.onUpdate((next) => {
    status = next;
    watching(next);
    if (key() !== told) { told = key(); onChange(); }
  });
}

export const current = () => status;

// The side menu's line: {label, count} or null. Progress in tens, so a download
// redraws the menu ten times, not a hundred.
export function toTell(profile) {
  if (!status || !status.supported || (profile && profile.isKid)) return null;
  if (status.phase === 'downloading' || status.phase === 'installing') return { label: t('Updating…'), count: `${Math.floor(status.progress * 10) * 10}%` };
  if (status.phase === 'ready') return { label: t('Restart to Update'), count: null };
  if (status.available && !status.dismissed) return { label: t('Update Available'), count: status.available.version };
  return null;
}
const key = () => JSON.stringify(toTell(null));

// What a failed update says.
const FAILED = {
  offline: t('No connection. Check the network and try again.'),
  busy: t('GitHub isn\'t responding right now. Try again in a while.'),
  signature: t('This download isn\'t signed by RSSTube, so it wasn\'t installed. RSSTube stays as it is.'),
  damaged: t('The download was damaged, so it wasn\'t installed. Try again.'),
  space: t('There isn\'t enough free space for the update.'),
  write: t('RSSTube couldn\'t write to its own folder.'),
  none: t('There is no newer version.')
};
const failed = (code) => FAILED[code] || t('Something went wrong.');

// The one way in, from the side menu or from Settings: what there is now, and what
// can be done about it.
export async function openUpdate() {
  if (!status) return;
  if (status.phase === 'ready') return restart();
  if (status.phase === 'downloading' || status.phase === 'installing') return progress();
  if (!status.available) return;
  const { version, notes } = status.available;
  const choice = await menu({
    title: t('RSSTube {version} is available', { version }),
    message: [t('You have {version}.', { version: status.version }), notes ? t('What\'s new:') + '\n' + notes : null].filter(Boolean).join('\n\n'),
    items: [
      { label: t('Update Now'), value: 'update', icon: 'download', detail: t('Your library and settings stay as they are.') },
      { label: t('Not Now'), value: 'later' },
      status.dismissed ? null : { label: t('Don\'t Show Again'), value: 'hide', detail: t('Until the next version. Settings still has it.') }
    ] });
  if (choice === 'hide') { await app('updateDismiss', version); return; }
  if (choice !== 'update') return;
  const done = app('updateInstall');
  await progress();
  const result = await done;
  if (result.phase === 'failed') await alert(t('Couldn\'t Update'), failed(result.error));
  else if (result.phase === 'ready') await restart();
}

// How the download goes. Backing out hides it; the update carries on, and the side
// menu says how far it is.
function progress() {
  return open('progress', (panel, close) => {
    const said = h('p.message');
    const fill = h('div.update-bar-fill');
    const draw = (next) => {
      // Done either way: what comes next is said by whoever opened this.
      if (next.phase === 'ready' || next.phase === 'failed') { watching = () => {}; close(true); return; }
      said.textContent = next.phase === 'installing' ? t('Checking and installing…')
        : next.phase === 'downloading' ? t('Downloading… {n}%', { n: Math.floor(next.progress * 100) }) : t('Starting…');
      fill.style.width = `${Math.round((next.phase === 'installing' ? 1 : next.progress) * 100)}%`;
    };
    panel.append(h('h2', t('Updating RSSTube')), said, h('div.update-bar', fill),
      h('div.buttons', { dataset: { row: '' } }, button('pill', { onclick: () => { watching = () => {}; close(null); } }, t('Hide'))));
    watching = draw;
    draw(status);
  }, { initial: (panel) => panel.querySelector('[data-f]') });
}

async function restart() {
  const version = status.available ? status.available.version : '';
  const choice = await menu({ title: t('RSSTube {version} is ready', { version }), message: t('It starts again in a moment, where you left off.'),
    items: [{ label: t('Restart Now'), value: 'restart', icon: 'restart' }, { label: t('Later'), value: 'later', detail: t('The side menu keeps it until you restart.') }] });
  if (choice === 'restart') await app('updateRestart');
}

// The rows for Settings, About.
export function settingsRows() {
  if (!status || status.reason === 'development') return [];
  if (!status.supported) return [{ note: t('This copy can\'t update itself because its folder isn\'t yours to change. Install it with install.sh to get updates here.') }];
  const value = status.phase === 'downloading' ? `${Math.floor(status.progress * 100)}%`
    : status.phase === 'installing' ? t('Installing') : status.phase === 'ready' ? t('Restart')
      : status.available ? status.available.version : status.checked ? t('Up to Date') : null;
  return [
    { id: 'update', label: t('Updates'), icon: 'download', value: value ?? undefined,
      detail: status.phase === 'ready' ? t('Restart RSSTube to use version {version}.', { version: status.available.version })
        : status.available ? t('Version {version} is available.', { version: status.available.version }) : t('This is version {version}.', { version: status.version }),
      onSelect: async () => {
        if (status.available || status.phase === 'ready') { await openUpdate(); return; }
        toast(t('Looking for a newer version…'));
        const next = await app('updateCheck');
        if (next.available) await openUpdate();
        else toast(next.checked ? t('RSSTube is up to date.') : t('GitHub didn\'t answer. Try again in a while.'));
      } },
    { id: 'updateChecks', label: t('Look for Updates'), icon: 'refresh', detail: t('Once a day RSSTube asks GitHub which version is the newest. Nothing about you is sent.'),
      value: status.checks, onSelect: async () => { status = await app('updateChecks', !status.checks); } }
  ];
}
