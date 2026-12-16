// Profiles: each has its own channels, playlists, watched videos and settings. A
// kid profile asks a parent before Settings, adding and changing the library; here
// a parent names it, chooses what the kid may pick in the lists, and sets a PIN.
// A profile's settings are the same on every device: what is set here, the TV does.

import { h, t, plural, sentences, icon, library, profileAvatar } from './base.js';
import { alert, confirm, prompt, toast } from './dialogs.js';
import { nameProblem } from './add.js';
import * as gate from './gate.js';

// The choices a kid profile's lists can offer, by section of the list options.
const OPTION_SECTIONS = [
  ['show', t('Lists'), { unwatched: t('Unwatched'), watchLater: t('Watch Later'), history: t('History'), all: t('All Videos') }],
  ['grouping', t('Group By'), { channel: t('Channel'), none: t('None'), folder: t('Folder') }],
  ['layout', t('Layout'), { shelves: t('Shelves'), grid: t('Grid'), list: t('List') }],
  ['sort', t('Sort'), { newest: t('Newest First'), oldest: t('Oldest First') }]
];

const nameOf = (profile) => profile.name || t('My Profile');
// Which profiles' settings are unfolded: a change redraws the page, which keeps them so.
const unfolded = new Set();

export async function draw(container) {
  const state = await library('state');
  if (!state || state.error) return;
  const page = h('div.settings');
  page.append(h('header.content-head', h('div.titles', h('h1', t('Profiles')),
    h('p', t('Each profile has its own channels, playlists, watched videos and settings. The profile chosen here is this browser\'s; a TV keeps its own.'))),
  h('div.tools', h('button.chip.on', { type: 'button', onclick: newProfile }, icon('plus'), t('New Profile')))));
  for (const profile of state.profiles) page.append(card(profile, profile.id === state.profile.id));
  const keep = container.scrollTop;
  container.replaceChildren(page);
  container.scrollTop = keep;
}

function card(profile, isOpen) {
  // The kid-mode settings open only with the PIN once one is set, never with the sum.
  const strong = async () => (isOpen ? gate.requireParent({ strong: true }) : (!profile.hasPIN || gate.askProfilePIN(profile.id)));
  const section = h('section.profile',
    h('div.row.head',
      h('span.name.with-avatar', profileAvatar(profile, nameOf(profile)),
        h('span', h('span', nameOf(profile), isOpen ? h('span.tag', t('open here')) : null, profile.isKid ? h('span.tag', t('kid')) : null, profile.isMain ? h('span.tag', t('main')) : null),
          h('small', profile.isMain ? t('The main profile. It can be renamed, never deleted, and it can\'t be a kid profile.') : profile.isKid ? (profile.hasPIN ? t('Locked with a parent PIN.') : t('Locked with a sum.')) : t('A profile for anyone.')))),
      h('div.buttons',
        isOpen ? null : h('button.small', { type: 'button', async onclick() { await library('switchProfile', profile.id); toast(t('Now in {name}.', { name: nameOf(profile) })); } }, t('Switch To')),
        h('button.small', { type: 'button', async onclick() {
          await prompt({ title: t('Profile Name'), value: profile.name, ok: t('Rename'), check: async (value) => nameProblem(await library('renameProfile', profile.id, value)) });
        } }, t('Rename')),
        h('button.small', { type: 'button', onclick: () => choosePhoto(profile) }, profile.photoVersion ? t('Change Photo') : t('Add Photo')),
        profile.photoVersion ? h('button.small', { type: 'button', async onclick() { await library('setProfilePhoto', profile.id, null); toast(t('Photo removed.')); } }, t('Remove Photo')) : null,
        profile.isMain ? null : h('button.small.danger', { type: 'button', async onclick() {
          if (profile.isKid && !(await strong())) return;
          if (await confirm({ title: t('Delete “{name}”?', { name: nameOf(profile) }), message: t('Its channels, playlists and history are deleted with it.'), ok: t('Delete Profile'), danger: true })) {
            await library('deleteProfile', profile.id);
          }
        } }, t('Delete')))));
  // The open profile's settings are in Settings; another's are here, folded away.
  if (!isOpen) {
    const folded = h('details.profile-settings', { open: unfolded.has(profile.id),
      ontoggle: () => { if (folded.open) unfolded.add(profile.id); else unfolded.delete(profile.id); } },
    h('summary', t('Settings')), settingsRows(profile, false));
    section.append(folded);
  }
  if (profile.isMain) return section;

  section.append(toggle(t('Kid Profile'), t('Asks a parent before Settings, adding, and changing the library.'), profile.isKid, async (isOn) => {
    if (!isOn && !(await strong())) return false;
    await library('setKid', profile.id, isOn);
    return true;
  }));
  if (!profile.isKid) return section;

  section.append(h('div.row',
    h('span.name', h('span', profile.hasPIN ? t('Parent PIN') : t('No Parent PIN')),
      h('small', t('Without one, a sum is the only lock. With one, these kid-mode settings need the PIN.'))),
    h('div.buttons',
      h('button.small', { type: 'button', async onclick() { if (await strong()) await setPIN(profile.id); } }, profile.hasPIN ? t('Change PIN') : t('Set a PIN')),
      profile.hasPIN ? h('button.small.danger', { type: 'button', async onclick() {
        if (!(await strong())) return;
        await library('removePIN', profile.id);
        toast(t('PIN removed.'));
      } }, t('Remove PIN')) : null)));

  // What the kid can choose in the side menu and above the list. Each section
  // keeps at least one: the server says no to turning off the last.
  const options = profile.listOptions;
  const groups = h('div.options');
  for (const [section_, heading, labels] of OPTION_SECTIONS) {
    groups.append(h('fieldset', h('legend', heading), Object.entries(labels).map(([value, label]) => {
      const box = h('input', { type: 'checkbox', checked: options[section_].includes(value), async onchange() {
        const isOn = box.checked;
        box.checked = !isOn;
        if (!(await strong())) return;
        const answer = await library('setListOption', profile.id, section_, value, isOn);
        if (answer && answer.error) { await alert(t('One Has to Stay On'), t('Each section needs at least one option.')); return; }
        box.checked = isOn;
      } });
      return h('label.check', box, label);
    })));
  }
  section.append(h('div.row.column', h('span.name', h('span', t('List Options')),
    h('small', t('What the kid can pick. An option that\'s off takes its actions with it: without Watch Later there is no Watch Later button either.'))), groups));
  return section;
}

// Keep Videos: how long a video nobody touched stays in a profile's library.
const KEEP = { threeMonths: t('3 Months'), oneYear: t('1 Year'), forever: t('Forever') };
// What a shorter period removes, said before it does. Forever removes nothing.
const GOES = { threeMonths: t('Videos older than 3 months that were never played or saved.'), oneYear: t('Videos older than 1 year that were never played or saved.') };

// What a profile sets for itself: what its lists hide, how its videos play, and
// what shows beside them. `isOpen`: the profile this browser has open.
const setterOf = (profile) => {
  const set = (patch) => library('setSettings', profile.id, patch);
  return { settings: profile.settings, set, flip: (key) => async (isOn) => { await set({ [key]: isOn }); return true; } };
};
const settingsRows = (profile, isOpen) => [...listRows(profile, isOpen), ...playerRows(profile)];

export function listRows(profile, isOpen) {
  const { settings, set, flip } = setterOf(profile);
  return [
    toggle(t('Hide Shorts'), t('Leaves YouTube Shorts out of the lists.'), settings.hideShorts, async (isOn) => {
      await set({ hideShorts: isOn });
      // Shorts come from a feed of their own, so the channels are read again.
      if (isOpen) library('refresh', {});
      return true;
    }),
    toggle(t('Hide Members-Only Videos'), t('They need a paid channel membership, so they never play here.'), settings.hideMembersOnly, flip('hideMembersOnly')),
    toggle(t('Mark Videos Watched at the End'), t('A video played to its end leaves Unwatched.'), settings.markWatchedWhenEnded, flip('markWatchedWhenEnded')),
    toggle(t('Show Search'), t('The search box in the side menu.'), profile.showsSearch, flip('showsSearch')),
    // A year until one is chosen; a name from a later version keeps everything, as the server reads it.
    choice(t('Keep Videos'), t('Videos you never played or saved go after this long. Each channel\'s 30 newest always stay, and so do History, Watch Later and playlists.'),
      KEEP[settings.keepVideos] ? settings.keepVideos : settings.keepVideos ? 'forever' : 'oneYear', Object.entries(KEEP), async (period, select) => {
        // A period that removes videos is asked about first, with how many would go.
        const goes = await library('keepVideosCount', profile.id, period);
        if (goes > 0 && !(await confirm({ title: plural(goes, 'Remove {n} Video?', 'Remove {n} Videos?'),
          message: sentences(GOES[period], t('History, Watch Later and playlists stay as they are.')), ok: t('Remove'), danger: true }))) {
          select.value = KEEP[settings.keepVideos] ? settings.keepVideos : settings.keepVideos ? 'forever' : 'oneYear';
          return;
        }
        await set({ keepVideos: period });
        if (goes > 0) toast(plural(goes, '{n} video removed.', '{n} videos removed.'));
      })
  ];
}

export function playerRows(profile) {
  const { settings, set, flip } = setterOf(profile);
  return [
    choice(t('Captions'), t('Whether videos start with captions on.'), String(settings.captionsOn),
      [['null', t('YouTube\'s Choice')], ['true', t('On')], ['false', t('Off')]], (value) => set({ captionsOn: JSON.parse(value) })),
    choice(t('Beside the Video'), t('What the player shows with the picture. A browser shows the description; the transcript is the TV app\'s.'), settings.details || 'description',
      [['none', t('Nothing')], ['description', t('Description')], ['transcript', t('Transcript')]], (value) => set({ details: value })),
    toggle(t('Lyrics from LRCLIB'), t('In the TV app, songs in Music playlists get lyrics from lrclib.net, a free lyrics library. It is sent the song\'s title and artist, and nothing about you.'),
      settings.lyricsLookup === true, flip('lyricsLookup'))
  ];
}

// A drop-down on a row.
export function choice(label, detail, value, options, change) {
  const select = h('select.picker', { 'aria-label': label, onchange: () => change(select.value, select) },
    options.map(([key, text]) => h('option', { value: key, selected: key === value }, text)));
  return h('label.row.switch', h('span.name', h('span', label), h('small', detail)), select);
}

// A switch on a row: `change(isOn)` answers whether it took.
export function toggle(label, detail, isOn, change) {
  const box = h('input', { type: 'checkbox', role: 'switch', checked: isOn, async onchange() {
    const wanted = box.checked;
    box.checked = !wanted;
    if (await change(wanted)) box.checked = wanted;
  } });
  return h('label.row.switch', h('span.name', h('span', label), h('small', detail)), box);
}

async function newProfile() {
  let made = null;
  await prompt({ title: t('New Profile'), placeholder: t('Name'), ok: t('Create'), check: async (value) => {
    const answer = await library('createProfile', value, false);
    if (answer && answer.error) return nameProblem(answer);
    made = answer;
    return null;
  } });
  if (made) toast(t('Profile made. Switch to it, or make it a kid profile, below.'));
}

// The side of the square a photo is kept at: the iOS app's size, plenty for a circle.
const PHOTO_SIZE = 256;

// A picture from this computer, cut to its middle square and made small, so the
// profile has the same photo on every device.
function choosePhoto(profile) {
  const input = h('input', { type: 'file', accept: 'image/*', async onchange() {
    const file = input.files[0];
    if (!file) return;
    let picture;
    try { picture = await createImageBitmap(file); } catch { await alert(t('That Isn\'t a Picture'), t('Choose a photo or an image file.')); return; }
    const side = Math.min(picture.width, picture.height);
    const canvas = h('canvas', { width: PHOTO_SIZE, height: PHOTO_SIZE });
    canvas.getContext('2d').drawImage(picture, (picture.width - side) / 2, (picture.height - side) / 2, side, side, 0, 0, PHOTO_SIZE, PHOTO_SIZE);
    picture.close();
    const answer = await library('setProfilePhoto', profile.id, canvas.toDataURL('image/jpeg', 0.85).split(',')[1]);
    if (answer && answer.error) { await alert(t('Couldn\'t Use That Picture'), t('Try another photo.')); return; }
    toast(t('Photo set. Every device shows it.'));
  } });
  input.click();
}

async function setPIN(profileID) {
  const enter = (title) => prompt({ title, message: t('4 to 6 digits.'), type: 'password', inputmode: 'numeric', ok: t('Continue'),
    check: (value) => (/^\d{4,6}$/.test(value.trim()) ? null : t('Use 4 to 6 digits.')) });
  const first = await enter(t('New Parent PIN'));
  if (first === null) return;
  const second = await enter(t('The Same PIN Again'));
  if (second === null) return;
  if (first.trim() !== second.trim()) { await alert(t('The PINs Didn\'t Match'), t('Nothing was changed.')); return; }
  const answer = await library('setPIN', profileID, first.trim());
  if (answer && answer.error) { await alert(t('Couldn\'t Set the PIN'), t('Use 4 to 6 digits.')); return; }
  toast(t('PIN set.'));
}
