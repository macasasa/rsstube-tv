// Settings: places, not switches. The top lists where things are, each with its
// state on the row ("Shorts hidden", "This Device"), and every choice is one page
// down: the open profile (one row to switch, add or edit), its library and how it
// watches, then where the library is kept and privacy, then the app. Also the
// profile switcher, and everything a parent sets up for a kid profile.

import { t, plural, sentences, library, app, profileAvatar, avatar, h, padName, folderIcon } from './base.js';
import { editFolder } from './folders.js';
import { page, menu, confirm, prompt, alert, toast, problem, numberPad } from './dialogs.js';
import { nameProblem } from './list.js';
import { pickFolder } from './add.js';
import * as gate from './gate.js';
import { openServer, storageName } from './server.js';
import { openActivity, sideLine } from './downloads.js';
import * as updates from './updates.js';
import { onControllers, readsLinuxControllers, browserControllers } from './nav.js';

const profileName = (profile) => profile.name || t('My Profile');

// `play(videoID)` plays one from a page under it.
export async function openSettings(play) {
  if (!(await gate.requireParent())) return;
  const info = await app('info');
  await page({ title: t('Settings'), build: async () => {
    const state = await library('state');
    const profile = state.profile;
    const channels = await library('channels');
    const folders = await library('folders');
    const server = await app('serverInfo');
    const profiles = state.profiles.length;
    const busy = sideLine(state);
    return [
      { id: 'profile', label: profileName(profile), leading: profileAvatar(profile),
        detail: [profile.isKid ? t('Kid profile') : null, plural(profiles, '{n} profile', '{n} profiles')].filter(Boolean).join(' · '),
        onSelect: () => openProfiles() },
      { heading: t('Library') },
      { label: t('Channels'), icon: 'user', next: true, value: channels.length ? String(channels.length) : undefined, onSelect: () => openChannels() },
      { label: t('Folders'), icon: 'folder', next: true, value: folders.length ? String(folders.length) : undefined, onSelect: () => openFolders() },
      { label: t('Import & Export'), icon: 'upload', detail: t('Channel lists (OPML) and the whole library, on a USB drive or in Downloads.'), onSelect: () => openImportExport() },
      state.mayDownload ? { id: 'activity', label: t('Activity'), icon: 'server', next: true, detail: t('Downloads to your server: what is on its way, waiting and there.'),
        value: busy ? `${busy.label} · ${busy.count}` : undefined, onSelect: () => openActivity(play) } : null,
      { heading: t('Watching') },
      // The switch people look for most, shown without opening the page.
      { label: t('Videos & Lists'), icon: 'text', next: true, value: profile.settings.hideShorts ? t('Shorts hidden') : undefined, onSelect: () => openVideosAndLists(profile.id) },
      // A chosen quality is worth seeing from here; Auto says nothing.
      { label: t('Player'), icon: 'play', next: true, value: state.device.quality ? qualityName(state.device.quality) : undefined, onSelect: () => openPlayer(profile.id, { withDevice: true }) },
      { note: t('Library and Watching belong to {name}. Each profile has its own.', { name: profileName(profile) }) },
      { heading: t('Data & Privacy') },
      { id: 'storage', label: t('Library Storage'), icon: server.mode === 'server' ? 'link' : 'tv', value: storageName(server),
        detail: server.mode === 'server' ? t('{address}, as {user}', server) : null, onSelect: async () => { await openServer(); return false; } },
      { label: t('Privacy'), icon: 'eye', onSelect: () => openPrivacy() },
      { heading: t('This Device') },
      { label: t('Controllers'), icon: 'gamepad', onSelect: () => openControllers() },
      { label: t('Full Screen'), icon: 'tv', onSelect: async () => { await app('toggleFullscreen'); return false; } },
      { heading: t('About') },
      { label: t('How RSSTube Works'), icon: 'info', onSelect: async () => { await howItWorks(); return false; } },
      ...updates.settingsRows(),
      { note: t('Version {version}. Your library is kept in {folder}.', { version: info.version, folder: server.mode === 'server' ? t('your RSSTube server') : info.dataFolder || t('memory only (nothing is saved in this run)') }) },
      { note: t('RSSTube is not affiliated with or endorsed by YouTube or Google. Contact: niko@myhappy.work') },
      { heading: '' },
      { id: 'quit', label: t('Quit RSSTube'), icon: 'power', onSelect: async () => { await app('quit'); return false; } }
    ];
  } });
}

// ---- One profile's preferences, a page at a time. Settings opens them for the open
// profile; a profile's own page for any profile, so a parent sets up a kid's with the
// same rows. Each page reads the profile again on every redraw.

const ownerNote = (profile) => ({ note: t('These belong to {name}. Other profiles have their own.', { name: profileName(profile) }) });

async function profilePage(title, profileID, rows) {
  await page({ title, build: async (api) => {
    const state = await library('state');
    const profile = state.profiles.find((item) => item.id === profileID);
    // Deleted while open (from the server's page, say).
    if (!profile) { queueMicrotask(() => api.close()); return []; }
    return rows(profile, state);
  } });
}

// Keep Videos: how long a video nobody touched stays in a profile's library.
const KEEP = { threeMonths: t('3 Months'), oneYear: t('1 Year'), forever: t('Forever') };
// What a shorter period removes, said before it does. Forever removes nothing.
const GOES = { threeMonths: t('Videos older than 3 months that were never played or saved.'), oneYear: t('Videos older than 1 year that were never played or saved.') };

// A period that removes videos is asked about first, with how many would go.
async function pickKeepVideos(profile) {
  const kept = profile.settings.keepVideos;
  // A name from a later version keeps everything, as the server reads it.
  const current = KEEP[kept] ? kept : kept ? 'forever' : 'oneYear';
  const period = await menu({ title: t('Keep Videos'), selected: current,
    items: Object.keys(KEEP).map((key) => ({ label: KEEP[key], value: key, checked: key === current })) });
  if (!period || period === kept) return false;
  const goes = await library('keepVideosCount', profile.id, period);
  if (goes > 0 && !(await confirm({ title: plural(goes, 'Remove {n} Video?', 'Remove {n} Videos?'),
    message: sentences(GOES[period], t('History, Watch Later and playlists stay as they are.')),
    ok: t('Remove'), danger: true }))) return false;
  await library('setSettings', profile.id, { keepVideos: period });
  if (goes > 0) toast(plural(goes, '{n} video removed.', '{n} videos removed.'));
  return true;
}

const toggle = (profileID, key, settings) => async () => { await library('setSettings', profileID, { [key]: !settings[key] }); };

function openVideosAndLists(profileID) {
  return profilePage(t('Videos & Lists'), profileID, (profile, state) => {
    const settings = profile.settings;
    return [
      { heading: t('What Shows') },
      { label: t('Hide Shorts'), detail: t('Reads each channel\'s long-form uploads, so Shorts never push real videos out of the list.'), value: settings.hideShorts, onSelect: async () => {
        await library('setSettings', profile.id, { hideShorts: !settings.hideShorts });
        // Shorts come from a different feed, so the channels are read again.
        if (profile.id === state.profile.id) library('refresh');
      } },
      { label: t('Hide Members-Only Videos'), detail: t('They need a paid channel membership, so they never play here.'), value: settings.hideMembersOnly, onSelect: toggle(profile.id, 'hideMembersOnly', settings) },
      { heading: t('Lists') },
      { label: t('Show Search'), detail: t('Search in the side menu looks through every video, whatever the list shows.'), value: profile.showsSearch,
        onSelect: async () => { await library('setSettings', profile.id, { showsSearch: !profile.showsSearch }); } },
      { label: t('Mark Videos Watched at the End'), detail: t('A video that plays to its end leaves Unwatched.'), value: settings.markWatchedWhenEnded, onSelect: toggle(profile.id, 'markWatchedWhenEnded', settings) },
      { heading: t('Library') },
      // A year until one is chosen, as the server reads no choice.
      { id: 'keep', label: t('Keep Videos'), detail: t('Videos you never played or saved go after this long. Each channel\'s 30 newest always stay, and so do History, Watch Later and playlists.'),
        value: KEEP[KEEP[settings.keepVideos] ? settings.keepVideos : settings.keepVideos ? 'forever' : 'oneYear'], onSelect: () => pickKeepVideos(profile) },
      ownerNote(profile)
    ];
  });
}

// `withDevice`: from Settings, the player's choices for this device come first.
// From another profile's page they don't, since they aren't that profile's.
function openPlayer(profileID, { withDevice = false } = {}) {
  return profilePage(t('Player'), profileID, (profile, state) => {
    const settings = profile.settings;
    const captions = settings.captionsOn === null ? t('YouTube\'s Choice') : settings.captionsOn ? t('On') : t('Off');
    const details = { none: t('Nothing'), description: t('Description'), transcript: t('Transcript') }[settings.details] || t('Description');
    return [
      ...(withDevice ? [
        { heading: t('This Device') },
        { label: t('Preferred Quality'), icon: 'quality', value: qualityName(state.device.quality), onSelect: async () => {
          const choice = await menu({ title: t('Preferred Quality'), message: t('A video without it plays in the nearest lower one.'), selected: state.device.quality || 'auto',
            items: [['auto', t('Auto')], ['hd2160', '2160p (4K)'], ['hd1440', '1440p'], ['hd1080', '1080p'], ['hd720', '720p'], ['large', '480p']]
              .map(([value, label]) => ({ label, value, checked: (state.device.quality || 'auto') === value })) });
          if (choice === null) return false;
          await library('setDevice', { quality: choice === 'auto' ? null : choice });
        } },
        { note: t('Preferred Quality is for this device, in every profile.') }
      ] : []),
      { heading: t('While Playing') },
      { label: t('Captions'), icon: 'captions', value: captions, onSelect: async () => {
        const choice = await menu({ title: t('Captions'), selected: String(settings.captionsOn), items: [
          { label: t('YouTube\'s Choice'), value: 'null', checked: settings.captionsOn === null },
          { label: t('On'), value: 'true', checked: settings.captionsOn === true },
          { label: t('Off'), value: 'false', checked: settings.captionsOn === false }] });
        if (choice === null) return false;
        await library('setSettings', profile.id, { captionsOn: JSON.parse(choice) });
      } },
      { label: t('Beside the Video'), icon: 'text', detail: t('What the player shows next to the picture.'), value: details, onSelect: async () => {
        const choice = await menu({ title: t('Beside the Video'), selected: settings.details, items: [
          { label: t('Nothing'), value: 'none', checked: settings.details === 'none' },
          { label: t('Description'), value: 'description', checked: settings.details === 'description' },
          { label: t('Transcript'), value: 'transcript', checked: settings.details === 'transcript' }] });
        if (choice === null) return false;
        await library('setSettings', profile.id, { details: choice });
      } },
      { heading: t('Music') },
      { label: t('Lyrics from LRCLIB'), icon: 'music', detail: t('Songs in Music playlists get lyrics from lrclib.net, a free lyrics library. RSSTube sends it the song\'s title and artist, and nothing about you.'),
        value: settings.lyricsLookup === true, onSelect: toggle(profile.id, 'lyricsLookup', settings) },
      { label: t('Lyrics'), icon: 'text', detail: t('Where a song\'s lyrics show while it plays.'),
        value: settings.lyricsPlacement === 'side' ? t('Beside the Picture') : t('On the Picture'), onSelect: async () => {
          const isSide = settings.lyricsPlacement === 'side';
          const choice = await menu({ title: t('Lyrics'), selected: isSide ? 'side' : 'picture', items: [
            { label: t('On the Picture'), detail: t('At the bottom, as in karaoke'), value: 'picture', checked: !isSide },
            { label: t('Beside the Picture'), detail: t('Every line, to read and choose from'), value: 'side', checked: isSide }] });
          if (choice === null) return false;
          await library('setSettings', profile.id, { lyricsPlacement: choice });
        } },
      ownerNote(profile)
    ];
  });
}

// ---- Controllers: the buttons, and every controller the app reads. It follows them
// live: press something on a controller and its row says so.

const BUTTON_GUIDE = () => [
  ['A', t('Select, or play')], ['B', t('Back')],
  ['X', t('Mark watched')], ['Y', t('Options')],
  ['LB', t('Previous video')], ['RB', t('Next video')],
  ['LT', t('Back 10 seconds')], ['RT', t('Ahead 10 seconds')],
  ['Start', t('Play or pause')], ['✛', t('Move, as the left stick')]
];

const inUse = (device) => !!device && !!device.lastInput && Date.now() - device.lastInput < 3000;

// One row per controller in the hand. Steam plays each through a pad of its own,
// which is the one read: a controller says so, and the pad has no row of its own
// when Steam said what is behind it (core/gamepads.js describe).
function connectedRows(devices) {
  const padFor = (player) => devices.find((device) => device.steam && device.player === player);
  return devices.filter((device) => !(device.steam && devices.some((other) => other.through === device.player))).map((device) => {
    if (device.steam) {
      return { static: true, label: (device.behind && device.behind.name) || t('Steam Input, player {n}', { n: device.player }),
        detail: device.behind ? t('Through Steam Input, as player {n}.', { n: device.player }) : t('A controller as Steam passes it on.'),
        value: inUse(device) ? t('In use') : undefined };
    }
    const detail = device.through ? t('Through Steam Input, as player {n}.', { n: device.through }) : {
      skipped: t('Steam plays it through a controller of its own, which is the one read.'),
      denied: t('Linux doesn\'t let RSSTube read it.'),
      gone: t('Not answering. Trying again.')
    }[device.status] || null;
    // Chromium's name ends with its IDs: "(STANDARD GAMEPAD Vendor: 054c ...)".
    const name = String(device.name || '').replace(/\s*\(.*\)\s*$/, '');
    return { static: true, label: name || t('Controller'), detail,
      value: inUse(device.through ? padFor(device.through) : device) ? t('In use') : undefined };
  });
}

async function openControllers() {
  let api = null;
  let timer = null;
  // Redrawn as controllers come, go and are used, and once more when "In use" has
  // gone stale.
  const stop = onControllers(() => {
    if (!api) return;
    api.refresh();
    clearTimeout(timer);
    timer = setTimeout(() => api && api.refresh(), 3100);
  });
  await page({ title: t('Controllers'), build: async (pageApi) => {
    api = pageApi;
    const linux = readsLinuxControllers();
    const devices = linux ? (await app('controllers')).devices : browserControllers();
    const rows = connectedRows(devices);
    return [
      { heading: t('Buttons') },
      { keys: BUTTON_GUIDE() },
      { note: t('On a keyboard: the arrows move, Enter selects, Escape goes back, M opens options, X marks watched, Space plays or pauses.') },
      { heading: t('Connected') },
      ...(rows.length ? rows : [{ note: t('No controller found. Connect one, or use a keyboard.') }]),
      { note: linux ? t('RSSTube reads every controller itself, so any of them drives it. The buttons shown are those of the one used last.')
        : t('The buttons shown are those of the controller used last.') }
    ];
  } });
  api = null;
  clearTimeout(timer);
  stop();
}

// ---- Files and privacy

function openImportExport() {
  return page({ title: t('Import & Export'), build: async () => [
    { heading: t('Channels') },
    { label: t('Import Channels (OPML)'), icon: 'download', detail: t('From another reader or the iPhone app.'), onSelect: () => importFile('opml') },
    { label: t('Export Channels (OPML)'), icon: 'upload', onSelect: () => exportFile('opml') },
    { heading: t('Whole Library') },
    { label: t('Export Library'), icon: 'upload', detail: t('Everything: profiles, channels, playlists, watched and progress.'), onSelect: () => exportFile('backup') },
    { label: t('Import Library'), icon: 'download', detail: t('Replaces this library with an exported one.'), onSelect: () => importFile('backup') },
    { note: t('Files are read from a USB drive, Downloads or the home folder, and written to the place you choose.') }
  ] });
}

function openPrivacy() {
  return page({ title: t('Privacy'), build: async () => [
    { note: t('The player blocks YouTube\'s ads and trackers, always. You never sign in to YouTube, and RSSTube has no account with anyone.') },
    { heading: t('Who RSSTube Talks To') },
    { note: t('YouTube, for videos and channels. lrclib.net, only when Lyrics from LRCLIB is on. Your own RSSTube server, when the library is kept there. GitHub once a day for the newest version\'s number, unless Look for Updates is off.') },
    { heading: '' },
    { label: t('Clear Player Data'), icon: 'trash', danger: true, detail: t('Cookies and cache YouTube\'s player left behind. Your library stays.'), onSelect: async () => {
      if (!(await confirm({ title: t('Clear Player Data?'), message: t('Removes the cookies and cache YouTube\'s player left behind. Your channels and history stay.'), ok: t('Clear'), danger: true }))) return false;
      await app('clearPlayerData');
      toast(t('Player data cleared.'));
      return false;
    } }
  ] });
}

const qualityName = (quality) => ({ hd2160: '2160p', hd1440: '1440p', hd1080: '1080p', hd720: '720p', large: '480p' }[quality] || t('Auto'));

export function howItWorks() {
  return alert(t('How RSSTube Works'), [
    t('You follow channels. RSSTube reads their public feeds, so you see every video they post, newest first, and nothing else: no recommendations, no Shorts unless you want them.'),
    t('Unwatched is your inbox. Watch Later, History and your playlists are in the side menu.'),
    t('On a controller: {a} plays, {x} marks watched, {y} opens a video\'s options, {b} goes back. In the player, the bumpers skip to the previous or next video and the triggers skip 10 seconds.',
      { a: padName('A'), x: padName('X'), y: padName('Y'), b: padName('B') })
  ].join('\n\n'));
}

// ---- Channels and folders

async function openChannels() {
  await page({ title: t('Channels'), build: async () => {
    const channels = await library('channels');
    if (!channels.length) return [{ note: t('No channels yet. Add one from the side menu.') }];
    return channels.map((channel) => ({
      id: channel.channelID, label: channel.title, leading: avatar(channel.title, channel.channelID, channel.avatarURL),
      detail: [channel.folder, channel.unwatched ? t('{n} unwatched', { n: channel.unwatched }) : null].filter(Boolean).join(' · ') || null,
      onSelect: async () => {
        const choice = await menu({ title: channel.title, items: [
          { label: t('Move to Folder…'), value: 'folder', icon: 'folder' },
          { label: t('Copy RSS Feed Link'), value: 'feed', icon: 'link' },
          { label: t('Unsubscribe'), value: 'remove', icon: 'trash', danger: true }] });
        if (choice === 'folder') {
          const folder = await pickFolder(channel.folder);
          if (folder !== undefined) await library('setFolder', channel.channelID, folder);
        } else if (choice === 'feed') {
          await app('copy', `https://www.youtube.com/feeds/videos.xml?channel_id=${channel.channelID}`);
          toast(t('Link copied.'));
        } else if (choice === 'remove') {
          if (await confirm({ title: t('Unsubscribe from {name}?', { name: channel.title }), message: t('Its videos leave your library. Videos in a playlist stay.'), ok: t('Unsubscribe'), danger: true })) {
            await library('unsubscribe', channel.channelID);
          }
        }
      }
    }));
  } });
}

async function openFolders() {
  await page({ title: t('Folders'), build: async () => {
    const folders = await library('folders');
    const channels = await library('channels');
    const icons = (await library('sidebar')).folderIcons;
    if (!folders.length) return [{ note: t('A folder is a name on its channels. Give a channel one in Channels, or when adding it.') }];
    return folders.map((folder) => ({
      id: folder, label: folder, leading: folderIcon(icons[folder]), value: String(channels.filter((channel) => channel.folder === folder).length),
      onSelect: async () => {
        const choice = await menu({ title: folder, items: [{ label: t('Edit Folder'), value: 'edit', icon: 'text', detail: t('Its name and its icon') }, { label: t('Remove Folder'), value: 'remove', icon: 'trash', danger: true }] });
        if (choice === 'edit') {
          await editFolder({ title: t('Edit Folder'), name: folder, icon: icons[folder] || 'folder',
            check: async ({ name, icon }) => {
              // The icon first: it goes with the name, and a folder merged into another keeps that one's.
              if ((icon !== (icons[folder] || 'folder')) && (await library('setFolderIcon', folder, icon)).error) return t('Something went wrong.');
              // Renaming onto another folder's name merges the two.
              return name !== folder && (await library('renameFolder', folder, name)).error ? t('Type a name.') : null;
            } });
        } else if (choice === 'remove') {
          if (await confirm({ title: t('Remove “{name}”?', { name: folder }), message: t('Its channels stay, without a folder.'), ok: t('Remove Folder'), danger: true })) await library('removeFolder', folder);
        }
      }
    }));
  } });
}

// ---- Files: with only a controller there is no file dialog, so the app offers
// the places a file is likely to be (a USB drive, Downloads, the home folder).

async function importFile(kind) {
  const files = await app('findFiles', kind === 'opml' ? ['.opml', '.xml'] : ['.json']);
  if (!files.length) {
    await alert(t('No File Found'), kind === 'opml'
      ? t('Put the .opml file on a USB drive or in Downloads, then try again.')
      : t('Put the exported library (.json) on a USB drive or in Downloads, then try again.'));
    return false;
  }
  const file = await menu({ title: kind === 'opml' ? t('Import Channels') : t('Import Library'),
    items: files.map((item) => ({ label: item.name, detail: item.place, value: item.path })) });
  if (!file) return false;
  if (kind === 'backup' && !(await confirm({ title: t('Replace This Library?'), message: t('Everything here is replaced by the file\'s library.'), ok: t('Replace'), danger: true }))) return false;
  toast(t('Importing…'));
  const result = await app(kind === 'opml' ? 'importOPML' : 'importBackup', file);
  if (result.error) { await alert(t('Couldn\'t Import'), problem(result.error)); return false; }
  if (kind === 'opml') {
    await channelsImported(result);
  } else {
    toast(t('Library imported.'));
  }
}

// How a channel file went, said the same way from a USB drive and from a phone.
export function channelsImported(result) {
  return alert(t('Channels Imported'), sentences(plural(result.added, '{n} channel added.', '{n} channels added.'),
    result.skipped ? plural(result.skipped, '{n} entry wasn\'t a YouTube channel.', '{n} entries weren\'t YouTube channels.') : null));
}

async function exportFile(kind) {
  const places = await app('places');
  const directory = await menu({ title: t('Export To'), items: places.map((place) => ({ label: place.name, detail: place.directory, value: place.directory, icon: place.removable ? 'download' : 'folder' })) });
  if (!directory) return false;
  const result = await app('exportTo', directory, kind);
  if (result.error) { await alert(t('Couldn\'t Export'), t('This place can\'t be written to.')); return false; }
  await alert(t('Exported'), result.file);
  return false;
}

// ---- Profiles

export async function switchProfile() {
  const state = await library('state');
  if (state.profiles.length < 2) return openProfiles();
  const choice = await menu({ title: t('Profiles'), selected: state.profile.id, items: [
    ...state.profiles.map((profile) => ({ label: profile.name || t('My Profile'), value: profile.id, checked: profile.id === state.profile.id, detail: profile.isKid ? t('Kid profile') : null })),
    { label: t('Manage Profiles…'), value: '\u0000manage', icon: 'gear' }
  ] });
  if (!choice || choice === state.profile.id) return;
  // Leaving a kid profile is the parent's to do.
  if (!(await gate.requireParent())) return;
  if (choice === '\u0000manage') return openProfiles();
  await library('switchProfile', choice);
}

async function openProfiles() {
  if (!(await gate.requireParent())) return;
  await page({ title: t('Profiles'), build: async () => {
    const state = await library('state');
    return [
      { note: t('Each profile has its own channels, playlists, watched videos and settings.') },
      ...state.profiles.map((profile) => ({
        id: profile.id, label: profile.name || t('My Profile'), leading: profileAvatar(profile),
        detail: [profile.id === state.profile.id ? t('Open now') : null, profile.isKid ? t('Kid profile') : null].filter(Boolean).join(' · ') || null,
        onSelect: () => openProfile(profile.id)
      })),
      { label: t('New Profile…'), icon: 'plus', onSelect: async () => {
        await prompt({ title: t('New Profile'), placeholder: t('Name'), check: async (value) => nameProblem(await library('createProfile', value, false)) });
      } }
    ];
  } });
}

async function openProfile(profileID) {
  let closed = false;
  await page({ title: t('Profile'), build: async (api) => {
    const state = await library('state');
    const profile = state.profiles.find((item) => item.id === profileID);
    if (!profile) { if (!closed) { closed = true; queueMicrotask(() => api.close()); } return []; }
    const isOpen = profile.id === state.profile.id;
    // The kid-mode rows open only with the PIN once one is set, never with the sum.
    const strong = async () => (isOpen ? gate.requireParent({ strong: true }) : (!profile.hasPIN || (await gate.askProfilePIN(profile.id)) === true));
    const rows = [
      { label: t('Name'), value: profile.name || t('My Profile'), onSelect: async () => {
        await prompt({ title: t('Profile Name'), value: profile.name, check: async (value) => nameProblem(await library('renameProfile', profile.id, value)) });
      } },
      !isOpen ? { label: t('Switch to This Profile'), icon: 'user', onSelect: async () => { await library('switchProfile', profile.id); toast(t('Now in {name}.', { name: profile.name || t('My Profile') })); } } : null
    ];
    if (!profile.isMain) {
      rows.push({ heading: t('Kid Mode') },
        { label: t('Kid Profile'), detail: t('Asks a parent before Settings, adding, and changing the library.'), value: profile.isKid, onSelect: async () => {
          if (profile.isKid && !(await strong())) return false;
          await library('setKid', profile.id, !profile.isKid);
        } });
      if (profile.isKid) {
        rows.push(
          { label: t('List Options'), detail: t('What the kid can choose in the side menu and the list.'), onSelect: async () => { if (await strong()) await openListOptions(profile.id); } },
          { label: profile.hasPIN ? t('Change Parent PIN') : t('Set a Parent PIN'), detail: t('Without one, a sum is the only lock. With one, these kid-mode settings need the PIN.'), onSelect: async () => { if (await strong()) await setPIN(profile.id); } },
          profile.hasPIN ? { label: t('Remove Parent PIN'), danger: true, onSelect: async () => { if (await strong()) await library('removePIN', profile.id); } } : null);
      }
    } else {
      rows.push({ note: t('This is the main profile. It can be renamed, never deleted, and it can\'t be a kid profile.') });
    }
    rows.push({ heading: t('Watching') },
      { label: t('Videos & Lists'), icon: 'text', next: true, value: profile.settings.hideShorts ? t('Shorts hidden') : undefined, onSelect: async () => { await openVideosAndLists(profile.id); } },
      { label: t('Player'), icon: 'play', onSelect: async () => { await openPlayer(profile.id); } });
    if (!profile.isMain) {
      rows.push({ heading: '' }, { label: t('Delete Profile'), danger: true, icon: 'trash', onSelect: async () => {
        if (profile.isKid && !(await strong())) return false;
        if (await confirm({ title: t('Delete “{name}”?', { name: profile.name }), message: t('Its channels, playlists and history are deleted with it.'), ok: t('Delete Profile'), danger: true })) {
          await library('deleteProfile', profile.id);
        }
      } });
    }
    return rows;
  } });
}

async function setPIN(profileID) {
  const enter = (title) => numberPad({ title, message: t('4 to 6 digits.'), length: { min: 4, max: 6 }, check: (digits) => (/^\d{4,6}$/.test(digits) ? digits : false) });
  const first = await enter(t('New Parent PIN'));
  if (!first) return;
  const second = await enter(t('The Same PIN Again'));
  if (!second) return;
  if (first !== second) { await alert(t('The PINs Didn\'t Match'), t('Nothing was changed.')); return; }
  await library('setPIN', profileID, first);
  toast(t('PIN set.'));
}

const OPTION_SECTIONS = [
  ['show', t('Show'), { unwatched: t('Unwatched'), watchLater: t('Watch Later'), history: t('History'), all: t('All Videos') }],
  ['grouping', t('Group By'), { channel: t('Channel'), none: t('None'), folder: t('Folder') }],
  ['layout', t('Layout'), { shelves: t('Shelves'), grid: t('Grid'), list: t('List') }],
  ['sort', t('Sort'), { newest: t('Newest First'), oldest: t('Oldest First') }]
];

async function openListOptions(profileID) {
  await page({ title: t('List Options'), build: async () => {
    const profile = (await library('state')).profiles.find((item) => item.id === profileID);
    if (!profile || !profile.listOptions) return [];
    const rows = [{ note: t('On means the kid can pick it. An option that\'s off takes its actions with it: without Watch Later there is no Watch Later button either.') }];
    for (const [section, heading, labels] of OPTION_SECTIONS) {
      rows.push({ heading });
      for (const [value, label] of Object.entries(labels)) {
        const isOn = profile.listOptions[section].includes(value);
        rows.push({ id: section + value, label, value: isOn, onSelect: async () => {
          const result = await library('setListOption', profileID, section, value, !isOn);
          if (result.error) { await alert(t('One Has to Stay On'), t('Each section needs at least one option.')); return false; }
        } });
      }
    }
    return rows;
  } });
}

void h;
