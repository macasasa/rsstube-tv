// Add from YouTube: the one way in for every link, as on the TV. What was typed is
// looked up by the server, which says what it is (a channel, a video, a playlist, a
// mix, a playlist shared from RSSTube); then there is one question per kind. Also
// here: the folder picker, and the starter channels for an empty library.

import { h, library, folderIcon, loadFolderIcons } from './base.js';
import { menu, prompt, alert, toast, modal, editFolder } from './dialogs.js';
import * as gate from './gate.js';

// What a refusal from adding means, said to a person.
export function problem(answer) {
  return {
    offline: 'The server can\'t reach YouTube right now. Try again in a while.',
    busy: 'YouTube isn\'t responding right now. Try again in a while.',
    notYouTube: 'Not a YouTube link.',
    notFound: 'Couldn\'t add this channel.',
    videoNotFound: 'Couldn\'t find this video.',
    playlistNotFound: 'Couldn\'t add this playlist. It may be private or deleted.',
    mixNotFound: 'Couldn\'t add this mix.',
    personalList: 'This list belongs to a YouTube account, and RSSTube has none, so it can\'t be followed.',
    damagedShared: 'Couldn\'t read this playlist. The link may have been cut short.'
  }[answer && answer.error] || 'Something went wrong.';
}

let show = () => {};   // shows a list once something was added: browse's choose
export function setup(given) { show = given.show; }

export async function addFromYouTube(initial = '') {
  if (!(await gate.requireParent())) return;
  const text = await prompt({
    title: 'Add from YouTube', value: initial, ok: 'Add', placeholder: 'youtube.com/@…',
    message: 'A channel, video or playlist link, a name like @veritasium, or a playlist shared from RSSTube.'
  });
  if (text === null || !text.trim()) return;
  toast('Looking it up…');
  const found = await library('lookup', text);
  if (!found || found.error) {
    if (found && found.error === 'signIn') return;
    await alert(found && found.error === 'personalList' ? 'Can\'t Follow This List' : 'Couldn\'t Add', problem(found));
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
      message: [found.video.authorName ? `By ${found.video.authorName}.` : null,
        list && list.kind === 'personal' ? 'The list it plays in belongs to a YouTube account.' : null, 'What do you want to add?'].filter(Boolean).join(' '),
      items: [
        { label: 'This Video to a Playlist', value: 'video', icon: 'playlistAdd' },
        { label: 'The Channel', value: 'channel', icon: 'user' },
        list && list.kind === 'playlist' ? { label: 'The Whole Playlist', value: 'playlist', icon: 'playlist' } : null,
        list && list.kind === 'mix' ? { label: 'The Whole Mix', value: 'mix', icon: 'music' } : null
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
      const choice = await menu({ title: 'Already Following', message: found.existing.name, items: [{ label: 'Show Playlist', value: true, icon: 'playlist' }] });
      if (choice) show({ playlistID: found.existing.id });
      return;
    }
    const by = found.ownerName ? `${found.count} videos by ${found.ownerName}.` : `${found.count} videos.`;
    const choice = await menu({ title: found.title || 'Playlist', message: `${by} New videos are added as the playlist grows. What do you want to add?`,
      items: [
        { label: 'The Whole Playlist', value: 'playlist', icon: 'playlist' },
        found.ownerChannelID ? { label: 'The Channel', value: 'channel', icon: 'user' } : null
      ] });
    if (choice === 'playlist') await follow(found.listID, found.link);
    else if (choice === 'channel') await subscribe((folder) => library('subscribeReference', { channelID: found.ownerChannelID }, folder));
    return;
  }

  if (found.type === 'mix') {
    const choice = await menu({ title: found.title || 'Mix',
      message: `${found.count} videos. YouTube changes a mix every time it plays, so RSSTube saves these as your own playlist.`,
      items: [{ label: 'The Whole Mix', value: true, icon: 'music' }] });
    if (choice) await saveMix(found.listID, null);
    return;
  }

  if (found.type === 'shared') {
    if (found.existing) { await alert('Already Following', found.existing.name); show({ playlistID: found.existing.id }); return; }
    const message = [`${found.count} videos, shared from RSSTube.`, found.profileName ? `It goes into the profile ${found.profileName}.` : null].filter(Boolean).join(' ');
    const choice = await menu({ title: found.title || 'Playlist', message, items: [{ label: 'Add Playlist', value: true, icon: 'playlist' }] });
    if (choice) done(await library('addShared', found.link), 'Playlist added.');
  }
}

// A channel link has one answer, so the only question is the folder.
async function subscribe(run) {
  const folder = await pickFolder(null, 'Add Channel');
  if (folder === undefined) return;
  toast('Adding the channel…');
  const result = await run(folder);
  if (!result || result.error) { await alert('Couldn\'t Add', problem(result)); return; }
  if (result.status === 'already') {
    const choice = await menu({ title: 'Already Subscribed', message: result.title, items: [{ label: 'Show Channel', value: true, icon: 'user' }] });
    if (!choice) return;
  } else {
    toast(`Added ${result.title}.`);
  }
  show({ scope: { type: 'channel', value: result.channelID }, playlistID: null, show: 'all' });
}

async function follow(listID, link) {
  toast('Reading the playlist…');
  done(await library('followPlaylist', listID, link), 'Playlist added.');
}

async function saveMix(listID, videoID) {
  toast('Reading the mix…');
  done(await library('saveMix', listID, videoID), 'Saved as a playlist.');
}

function done(result, message) {
  if (!result || result.error) { alert('Couldn\'t Add', problem(result)); return; }
  toast(result.status === 'already' ? 'Already following.' : message);
  show({ playlistID: result.id });
}

// The one folder picker (adding a channel, Move to Folder). Resolves with the
// folder's name, null for none, or undefined when backed out of.
export async function pickFolder(selected = null, title = 'Move to Folder', anchor = null) {
  const folders = await library('folders');
  if (!Array.isArray(folders)) return undefined;
  // With no folders yet, adding a channel doesn't stop to ask about them.
  if (!folders.length && title === 'Add Channel') return null;
  await loadFolderIcons();
  const icons = (await library('sidebar')).folderIcons || {};
  const choice = await menu({ title, anchor, message: title === 'Add Channel' ? 'Which folder does it go in?' : null, items: [
    { label: 'No Folder', value: '+none', icon: 'close', checked: !selected },
    ...folders.map((folder) => ({ label: folder, value: 'folder:' + folder, leading: folderIcon(icons[folder]), checked: folder === selected })),
    { label: 'New Folder…', value: '+new', icon: 'plus' }
  ] });
  if (choice === null) return undefined;
  if (choice === '+none') return null;
  if (choice !== '+new') return choice.slice('folder:'.length);
  // Never empty; an existing folder's name in another case means that folder. The
  // icon waits on the server for the folder, which is there once a channel has it.
  const made = await editFolder({ title: 'New Folder', ok: 'Create',
    check: async ({ name, icon }) => { const answer = icon !== 'folder' ? await library('setFolderIcon', name, icon) : null; return answer && answer.error ? 'Type a name.' : null; } });
  return made === null ? undefined : made.name;
}

export async function moveToFolder(channelID, anchor = null) {
  if (!(await gate.requireParent())) return;
  const channels = await library('channels');
  const channel = Array.isArray(channels) && channels.find((item) => item.channelID === channelID);
  if (!channel) return;
  const folder = await pickFolder(channel.folder, 'Move to Folder', anchor);
  if (folder === undefined || folder === channel.folder) return;
  await library('setFolder', channelID, folder);
  toast(folder ? `Moved to ${folder}.` : 'Taken out of its folder.');
}

// Which playlists hold the video, each a switch, and a new one.
export async function addToPlaylist(videoID, anchor = null) {
  if (!(await gate.requireParent())) return;
  const playlists = await library('playlistPicker', videoID);
  if (!Array.isArray(playlists)) return;
  const choice = await menu({ title: 'Add to Playlist', anchor, items: [
    ...playlists.map((playlist) => ({ label: playlist.name, value: playlist.id, icon: playlist.kind === 'music' ? 'music' : 'playlist', checked: playlist.contains })),
    { label: 'New Playlist…', value: '+new', icon: 'plus' }
  ] });
  if (!choice) return;
  if (choice === '+new') {
    let made = null;
    await prompt({ title: 'New Playlist', ok: 'Create', placeholder: 'Name', check: async (name) => {
      const answer = await library('createPlaylist', name, 'videos', videoID);
      if (answer && answer.error) return nameProblem(answer);
      made = answer;
      return null;
    } });
    if (!made) return;
    // Asked after the name, as on the TV: how the playlist plays.
    const kind = await pickKind('videos');
    if (kind === 'music') await library('setPlaylistSettings', made.id, { kind: 'music' });
    toast(`Added to “${made.name}”.`);
    return;
  }
  const picked = playlists.find((playlist) => playlist.id === choice);
  await library('toggleItem', choice, videoID);
  toast(picked.contains ? `Removed from “${picked.name}”.` : `Added to “${picked.name}”.`);
}

export const nameProblem = (answer) => (!answer || !answer.error ? null
  : answer.error === 'empty' ? 'Type a name.' : answer.error === 'long' ? 'That name is too long.' : 'There\'s already one with this name.');

export function pickKind(selected = 'videos') {
  return menu({ title: 'Plays As', message: 'Music plays every video from the start and keeps no watched state or history.',
    items: [{ label: 'Videos', value: 'videos', icon: 'playlist', checked: selected === 'videos' }, { label: 'Music', value: 'music', icon: 'music', checked: selected === 'music' }] });
}

// For an empty library: a few well-known channels to start from, picked by tapping.
export async function pickStarters() {
  if (!(await gate.requireParent())) return;
  const language = navigator.language || '';
  const suggestions = await library('starterChannels', language.split('-')[1] || null, language.split('-')[0] || null);
  if (!Array.isArray(suggestions) || !suggestions.length) return;
  const picked = new Set();
  const chosen = await modal('ask.wide', (close) => {
    const go = h('button.primary', { type: 'button', onclick: () => (picked.size ? close([...picked]) : toast('Pick at least one.')) }, 'Pick a Few Channels');
    const grid = h('div.starter-grid', suggestions.map((channel) => {
      const tile = h('button.starter', { type: 'button', 'aria-pressed': 'false', onclick() {
        if (picked.has(channel.channelID)) picked.delete(channel.channelID); else picked.add(channel.channelID);
        tile.setAttribute('aria-pressed', String(picked.has(channel.channelID)));
        go.textContent = picked.size ? `Follow ${picked.size} and Start` : 'Pick a Few Channels';
      } }, h('strong', channel.name), h('small', channel.topic));
      return tile;
    }));
    return [h('h2', 'Start with a few'), h('p', 'Follow the channels you like and see every video they post, newest first. Add your own any time.'), grid,
      h('div.buttons.end', h('button', { type: 'button', onclick: () => close(null) }, 'Cancel'), go)];
  });
  if (!chosen) return;
  toast('Getting your first videos…');
  await library('addStarterChannels', suggestions.filter((channel) => chosen.includes(channel.channelID)));
}
