// Add from YouTube: the one way in for every link, as on the TV. What was typed is
// looked up by the server, which says what it is (a channel, a video, a playlist, a
// mix, a playlist shared from RSSTube); then there is one question per kind. Also
// here: the folder picker, and the starter channels for an empty library.

import { h, t, plural, sentences, library, folderIcon, loadFolderIcons } from './base.js';
import { menu, prompt, alert, toast, modal, editFolder } from './dialogs.js';
import * as gate from './gate.js';

// What a refusal from adding means, said to a person.
export function problem(answer) {
  return {
    offline: t('The server can\'t reach YouTube right now. Try again in a while.'),
    busy: t('YouTube isn\'t responding right now. Try again in a while.'),
    notYouTube: t('Not a YouTube link.'),
    notFound: t('Couldn\'t add this channel.'),
    videoNotFound: t('Couldn\'t find this video.'),
    playlistNotFound: t('Couldn\'t add this playlist. It may be private or deleted.'),
    mixNotFound: t('Couldn\'t add this mix.'),
    personalList: t('This list belongs to a YouTube account, and RSSTube has none, so it can\'t be followed.'),
    damagedShared: t('Couldn\'t read this playlist. The link may have been cut short.')
  }[answer && answer.error] || t('Something went wrong.');
}

let show = () => {};   // shows a list once something was added: browse's choose
export function setup(given) { show = given.show; }

export async function addFromYouTube(initial = '') {
  if (!(await gate.requireParent())) return;
  const text = await prompt({
    title: t('Add from YouTube'), value: initial, ok: t('Add'), placeholder: 'youtube.com/@…',
    message: t('A channel, video or playlist link, a name like @veritasium, or a playlist shared from RSSTube.')
  });
  if (text === null || !text.trim()) return;
  toast(t('Looking it up…'));
  const found = await library('lookup', text);
  if (!found || found.error) {
    if (found && found.error === 'signIn') return;
    await alert(found && found.error === 'personalList' ? t('Can\'t Follow This List') : t('Couldn\'t Add'), problem(found));
    return addFromYouTube(text);
  }
  await answer(found);
}

async function answer(found) {
  if (found.type === 'channel') return subscribe((folder) => library('subscribe', found.link, folder));

  if (found.type === 'video') {
    const list = found.list;
    const choice = await menu({
      title: found.video.title,
      message: sentences(found.video.authorName ? t('By {name}.', { name: found.video.authorName }) : null,
        list && list.kind === 'personal' ? t('The list it plays in belongs to a YouTube account.') : null, t('What do you want to add?')),
      items: [
        { label: t('This Video to a Playlist'), value: 'video', icon: 'playlistAdd' },
        { label: t('The Channel'), value: 'channel', icon: 'user' },
        list && list.kind === 'playlist' ? { label: t('The Whole Playlist'), value: 'playlist', icon: 'playlist' } : null,
        list && list.kind === 'mix' ? { label: t('The Whole Mix'), value: 'mix', icon: 'music' } : null
      ]
    });
    if (choice === 'video') {
      const videoID = await library('addVideo', found.video, found.description);
      if (typeof videoID === 'string') await addToPlaylist(videoID);
    } else if (choice === 'channel') {
      await subscribe((folder) => library('subscribeReference', found.video.authorChannelID ? { channelID: found.video.authorChannelID } : { video: found.video.videoID }, folder));
    } else if (choice === 'playlist') await follow(list.listID, found.link);
    else if (choice === 'mix') await saveMix(list.listID, found.video.videoID);
    return;
  }

  if (found.type === 'playlist') {
    if (found.existing) {
      const choice = await menu({ title: t('Already Following'), message: found.existing.name, items: [{ label: t('Show Playlist'), value: true, icon: 'playlist' }] });
      if (choice) show({ playlistID: found.existing.id });
      return;
    }
    const by = found.ownerName ? plural(found.count, '{n} video by {owner}.', '{n} videos by {owner}.', { owner: found.ownerName }) : plural(found.count, '{n} video.', '{n} videos.');
    const choice = await menu({ title: found.title || t('Playlist'), message: sentences(by, t('New videos are added as the playlist grows. What do you want to add?')),
      items: [
        { label: t('The Whole Playlist'), value: 'playlist', icon: 'playlist' },
        found.ownerChannelID ? { label: t('The Channel'), value: 'channel', icon: 'user' } : null
      ] });
    if (choice === 'playlist') await follow(found.listID, found.link);
    else if (choice === 'channel') await subscribe((folder) => library('subscribeReference', { channelID: found.ownerChannelID }, folder));
    return;
  }

  if (found.type === 'mix') {
    const choice = await menu({ title: found.title || t('Mix'),
      message: sentences(plural(found.count, '{n} video.', '{n} videos.'), t('YouTube changes a mix every time it plays, so RSSTube saves these as your own playlist.')),
      items: [{ label: t('The Whole Mix'), value: true, icon: 'music' }] });
    if (choice) await saveMix(found.listID, null);
    return;
  }

  if (found.type === 'shared') {
    if (found.existing) { await alert(t('Already Following'), found.existing.name); show({ playlistID: found.existing.id }); return; }
    const message = sentences(plural(found.count, '{n} video, shared from RSSTube.', '{n} videos, shared from RSSTube.'),
      found.profileName ? t('It goes into the profile {name}.', { name: found.profileName }) : null);
    const choice = await menu({ title: found.title || t('Playlist'), message, items: [{ label: t('Add Playlist'), value: true, icon: 'playlist' }] });
    if (choice) done(await library('addShared', found.link), t('Playlist added.'));
  }
}

// A channel link has one answer, so the only question is the folder.
async function subscribe(run) {
  const folder = await pickFolder(null, t('Add Channel'));
  if (folder === undefined) return;
  toast(t('Adding the channel…'));
  const result = await run(folder);
  if (!result || result.error) { await alert(t('Couldn\'t Add'), problem(result)); return; }
  if (result.status === 'already') {
    const choice = await menu({ title: t('Already Subscribed'), message: result.title, items: [{ label: t('Show Channel'), value: true, icon: 'user' }] });
    if (!choice) return;
  } else {
    toast(t('Added {name}.', { name: result.title }));
  }
  show({ scope: { type: 'channel', value: result.channelID }, playlistID: null, show: 'all' });
}

async function follow(listID, link) {
  toast(t('Reading the playlist…'));
  done(await library('followPlaylist', listID, link), t('Playlist added.'));
}

async function saveMix(listID, videoID) {
  toast(t('Reading the mix…'));
  done(await library('saveMix', listID, videoID), t('Saved as a playlist.'));
}

function done(result, message) {
  if (!result || result.error) { alert(t('Couldn\'t Add'), problem(result)); return; }
  toast(result.status === 'already' ? t('Already following.') : message);
  show({ playlistID: result.id });
}

// The one folder picker (adding a channel, Move to Folder). Resolves with the
// folder's name, null for none, or undefined when backed out of.
export async function pickFolder(selected = null, title = t('Move to Folder'), anchor = null) {
  const folders = await library('folders');
  if (!Array.isArray(folders)) return undefined;
  // With no folders yet, adding a channel doesn't stop to ask about them.
  if (!folders.length && title === t('Add Channel')) return null;
  await loadFolderIcons();
  const icons = (await library('sidebar')).folderIcons || {};
  const choice = await menu({ title, anchor, message: title === t('Add Channel') ? t('Which folder does it go in?') : null, items: [
    { label: t('No Folder'), value: '+none', icon: 'close', checked: !selected },
    ...folders.map((folder) => ({ label: folder, value: 'folder:' + folder, leading: folderIcon(icons[folder]), checked: folder === selected })),
    { label: t('New Folder…'), value: '+new', icon: 'plus' }
  ] });
  if (choice === null) return undefined;
  if (choice === '+none') return null;
  if (choice !== '+new') return choice.slice('folder:'.length);
  // Never empty; an existing folder's name in another case means that folder. The
  // icon waits on the server for the folder, which is there once a channel has it.
  const made = await editFolder({ title: t('New Folder'), ok: t('Create'),
    check: async ({ name, icon }) => { const answer = icon !== 'folder' ? await library('setFolderIcon', name, icon) : null; return answer && answer.error ? t('Type a name.') : null; } });
  return made === null ? undefined : made.name;
}

export async function moveToFolder(channelID, anchor = null) {
  if (!(await gate.requireParent())) return;
  const channels = await library('channels');
  const channel = Array.isArray(channels) && channels.find((item) => item.channelID === channelID);
  if (!channel) return;
  const folder = await pickFolder(channel.folder, t('Move to Folder'), anchor);
  if (folder === undefined || folder === channel.folder) return;
  await library('setFolder', channelID, folder);
  toast(folder ? t('Moved to {name}.', { name: folder }) : t('Taken out of its folder.'));
}

// Which playlists hold the video, each a switch, and a new one.
export async function addToPlaylist(videoID, anchor = null) {
  if (!(await gate.requireParent())) return;
  const playlists = await library('playlistPicker', videoID);
  if (!Array.isArray(playlists)) return;
  const choice = await menu({ title: t('Add to Playlist'), anchor, items: [
    ...playlists.map((playlist) => ({ label: playlist.name, value: playlist.id, icon: playlist.kind === 'music' ? 'music' : 'playlist', checked: playlist.contains })),
    { label: t('New Playlist…'), value: '+new', icon: 'plus' }
  ] });
  if (!choice) return;
  if (choice === '+new') {
    let made = null;
    await prompt({ title: t('New Playlist'), ok: t('Create'), placeholder: t('Name'), check: async (name) => {
      const answer = await library('createPlaylist', name, 'videos', videoID);
      if (answer && answer.error) return nameProblem(answer);
      made = answer;
      return null;
    } });
    if (!made) return;
    // Asked after the name, as on the TV: how the playlist plays.
    const kind = await pickKind('videos');
    if (kind === 'music') await library('setPlaylistSettings', made.id, { kind: 'music' });
    toast(t('Added to “{name}”.', { name: made.name }));
    return;
  }
  const picked = playlists.find((playlist) => playlist.id === choice);
  await library('toggleItem', choice, videoID);
  toast(picked.contains ? t('Removed from “{name}”.', { name: picked.name }) : t('Added to “{name}”.', { name: picked.name }));
}

export const nameProblem = (answer) => (!answer || !answer.error ? null
  : answer.error === 'empty' ? t('Type a name.') : answer.error === 'long' ? t('That name is too long.') : t('There\'s already one with this name.'));

export function pickKind(selected = 'videos') {
  return menu({ title: t('Plays As'), message: t('Music plays every video from the start and keeps no watched state or history.'),
    items: [{ label: t('Videos'), value: 'videos', icon: 'playlist', checked: selected === 'videos' }, { label: t('Music'), value: 'music', icon: 'music', checked: selected === 'music' }] });
}

// For an empty library: a few well-known channels to start from, picked by tapping.
export async function pickStarters() {
  if (!(await gate.requireParent())) return;
  const language = navigator.language || '';
  const suggestions = await library('starterChannels', language.split('-')[1] || null, language.split('-')[0] || null);
  if (!Array.isArray(suggestions) || !suggestions.length) return;
  const picked = new Set();
  const chosen = await modal('ask.wide', (close) => {
    const go = h('button.primary', { type: 'button', onclick: () => (picked.size ? close([...picked]) : toast(t('Pick at least one.'))) }, t('Pick a Few Channels'));
    const grid = h('div.starter-grid', suggestions.map((channel) => {
      const tile = h('button.starter', { type: 'button', 'aria-pressed': 'false', onclick() {
        if (picked.has(channel.channelID)) picked.delete(channel.channelID); else picked.add(channel.channelID);
        tile.setAttribute('aria-pressed', String(picked.has(channel.channelID)));
        go.textContent = picked.size ? t('Follow {n} and Start', { n: picked.size }) : t('Pick a Few Channels');
      } }, h('strong', channel.name), h('small', t(channel.topic)));
      return tile;
    }));
    return [h('h2', t('Start with a few')), h('p', t('Follow the channels you like and see every video they post, newest first. Add your own any time.')), grid,
      h('div.buttons.end', h('button', { type: 'button', onclick: () => close(null) }, t('Cancel')), go)];
  });
  if (!chosen) return;
  toast(t('Getting your first videos…'));
  await library('addStarterChannels', suggestions.filter((channel) => chosen.includes(channel.channelID)));
}
