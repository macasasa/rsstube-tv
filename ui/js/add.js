// Add from YouTube: the one way in for every link. A link is found in what was
// typed, looked up so the question names what was found, and then there's one
// question per kind of link. Also here: the two pickers adding leads to (a folder
// for a channel, a playlist for a video).

import { t, plural, sentences, library, folderIcon } from './base.js';
import { editFolder } from './folders.js';
import { menu, prompt, alert, toast, problem } from './dialogs.js';
import { nameProblem, pickKind, show } from './list.js';
import * as gate from './gate.js';

export async function addFromYouTube(initial = '') {
  if (!(await gate.requireParent())) return;
  const text = await prompt({
    title: t('Add from YouTube'), value: initial, paste: true, ok: t('Add'),
    message: t('A channel, video or playlist link, a name like @veritasium, or a playlist shared from RSSTube.'),
    placeholder: 'youtube.com/@…'
  });
  if (text === null || !text.trim()) return;
  toast(t('Looking it up…'));
  const found = await library('lookup', text);
  if (found.error) { await alert(found.error === 'personalList' ? t('Can\'t Follow This List') : t('Couldn\'t Add'), problem(found.error)); return addFromYouTube(text); }
  await answer(found);
}

// A link that came from a phone: the same lookup and the same question, without
// the field to type it in.
export async function addLink(link) {
  toast(t('Looking it up…'));
  const found = await library('lookup', link);
  if (found.error) { await alert(found.error === 'personalList' ? t('Can\'t Follow This List') : t('Couldn\'t Add'), problem(found.error)); return; }
  await answer(found);
}

async function answer(found) {
  if (found.type === 'channel') return subscribe(() => library('subscribe', found.link));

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
        list && list.kind === 'mix' ? { label: t('The Whole Mix'), value: 'mix', icon: 'music' } : null,
        { label: t('Cancel'), value: null }
      ]
    });
    if (choice === 'video') {
      const videoID = await library('addVideo', found.video, found.description);
      await addToPlaylist(videoID);
    } else if (choice === 'channel') {
      await subscribe((folder) => library('subscribeReference', found.video.authorChannelID ? { channelID: found.video.authorChannelID } : { video: found.video.videoID }, folder));
    } else if (choice === 'playlist') await follow(list.listID, found.link);
    else if (choice === 'mix') await saveMix(list.listID, found.video.videoID);
    return;
  }

  if (found.type === 'playlist') {
    if (found.existing) {
      const choice = await menu({ title: t('Already Following'), message: found.existing.name,
        items: [{ label: t('Show Playlist'), value: true }, { label: t('OK'), value: false }] });
      if (choice) show({ playlistID: found.existing.id });
      return;
    }
    const by = found.ownerName ? plural(found.count, '{n} video by {owner}.', '{n} videos by {owner}.', { owner: found.ownerName }) : plural(found.count, '{n} video.', '{n} videos.');
    const choice = await menu({ title: found.title || t('Playlist'), message: sentences(by, t('New videos are added as the playlist grows. What do you want to add?')),
      items: [
        { label: t('The Whole Playlist'), value: 'playlist', icon: 'playlist' },
        found.ownerChannelID ? { label: t('The Channel'), value: 'channel', icon: 'user' } : null,
        { label: t('Cancel'), value: null }
      ] });
    if (choice === 'playlist') await follow(found.listID, found.link);
    else if (choice === 'channel') await subscribe((folder) => library('subscribeReference', { channelID: found.ownerChannelID }, folder));
    return;
  }

  if (found.type === 'mix') {
    const choice = await menu({ title: found.title || t('Mix'),
      message: sentences(plural(found.count, '{n} video.', '{n} videos.'), t('YouTube changes a mix every time it plays, so RSSTube saves these as your own playlist.')),
      items: [{ label: t('The Whole Mix'), value: true, icon: 'music' }, { label: t('Cancel'), value: null }] });
    if (choice) await saveMix(found.listID, null);
    return;
  }

  if (found.type === 'shared') {
    if (found.existing) { await alert(t('Already Following'), found.existing.name); show({ playlistID: found.existing.id }); return; }
    const message = sentences(plural(found.count, '{n} video, shared from RSSTube.', '{n} videos, shared from RSSTube.'),
      found.profileName ? t('It goes into the profile {name}.', { name: found.profileName }) : null);
    const choice = await menu({ title: found.title || t('Playlist'), message, items: [{ label: t('Add Playlist'), value: true, icon: 'playlist' }, { label: t('Cancel'), value: null }] });
    if (!choice) return;
    done(await library('addShared', found.link), t('Playlist added.'));
  }
}

// A channel link has one answer, so the only question is the folder.
async function subscribe(run) {
  const folder = await pickFolder(null, t('Add Channel'));
  if (folder === undefined) return;
  toast(t('Adding the channel…'));
  const result = await run(folder);
  if (result.error) { await alert(t('Couldn\'t Add'), problem(result.error)); return; }
  if (result.status === 'already') {
    const choice = await menu({ title: t('Already Subscribed'), message: result.title, items: [{ label: t('Show Channel'), value: true }, { label: t('OK'), value: false }] });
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
  if (result.error) { alert(t('Couldn\'t Add'), problem(result.error)); return; }
  toast(result.status === 'already' ? t('Already following.') : message);
  show({ playlistID: result.id });
}

// The one folder picker (adding a channel, Move to Folder). Resolves with the
// folder's name, null for none, or undefined when backed out of.
export async function pickFolder(selected = null, title = t('Move to Folder')) {
  const folders = await library('folders');
  // With no folders yet, adding a channel doesn't stop to ask about them.
  if (!folders.length && title === t('Add Channel')) return null;
  const icons = (await library('sidebar')).folderIcons;
  const choice = await menu({ title, selected: selected ?? '\u0000none', items: [
    { label: t('No Folder'), value: '\u0000none', checked: !selected },
    ...folders.map((folder) => ({ label: folder, value: folder, leading: folderIcon(icons[folder]), checked: folder === selected })),
    { label: t('New Folder…'), value: '\u0000new', icon: 'plus' }
  ] });
  if (choice === null) return undefined;
  if (choice === '\u0000none') return null;
  if (choice !== '\u0000new') return choice;
  // Never empty; an existing folder's name in another case means that folder. The
  // icon waits on the server for the folder, which is there once a channel has it.
  const made = await editFolder({ title: t('New Folder'), ok: t('Create'),
    check: async ({ name, icon }) => (icon !== 'folder' && (await library('setFolderIcon', name, icon)).error ? t('Type a name.') : null) });
  return made === null ? undefined : made.name;
}

export async function moveToFolder(channelID) {
  if (!(await gate.requireParent())) return;
  const channel = (await library('channels')).find((item) => item.channelID === channelID);
  if (!channel) return;
  const folder = await pickFolder(channel.folder);
  if (folder !== undefined) await library('setFolder', channelID, folder);
}

// Add to Playlist: ticks the playlists the video is in; a choice adds or removes
// at once and the picker stays open for more.
export async function addToPlaylist(videoID) {
  if (!(await gate.requireParent())) return;
  let last;
  for (;;) {
    const playlists = await library('playlistPicker', videoID);
    const choice = await menu({ title: t('Add to Playlist'), selected: last, items: [
      ...playlists.map((playlist) => ({ label: playlist.name, value: playlist.id, icon: playlist.kind === 'music' ? 'music' : 'playlist', checked: playlist.contains })),
      { label: t('New Playlist…'), value: '\u0000new', icon: 'plus' },
      { label: t('Done'), value: null }
    ] });
    if (choice === null) return;
    if (choice !== '\u0000new') { await library('toggleItem', choice, videoID); last = choice; continue; }
    const kind = { value: 'videos' };
    const name = await prompt({ title: t('New Playlist'), placeholder: t('Name'), check: async (value) => {
      const checked = await library('createPlaylist', value, kind.value, videoID);
      return nameProblem(checked);
    } });
    if (name === null) continue;
    // Asked after the name, like the phone app: how the playlist plays.
    const created = (await library('playlistPicker', videoID)).find((playlist) => playlist.name.toLowerCase() === name.trim().toLowerCase());
    const picked = await pickKind('videos');
    if (created && picked === 'music') await library('setPlaylistSettings', created.id, { kind: 'music' });
    toast(t('Added to {name}.', { name: name.trim() }));
    return;
  }
}
