// Channels: every channel the open profile follows, and its folders. A folder is
// only a name on its channels, so renaming one onto another's name merges the two,
// and removing one keeps its channels.

import { h, t, icon, library, avatar, plural, folderIcon, loadFolderIcons } from './base.js';
import { confirm, toast, copyText, editFolder as folderDialog } from './dialogs.js';
import { addFromYouTube, moveToFolder } from './add.js';
import * as gate from './gate.js';

let filterText = '';

// Draws the page into `container`. `show(patch)` opens a list (a channel's videos).
export async function draw(container, { show }) {
  const [channels, folders, sidebar] = await Promise.all([library('channels'), library('folders'), library('sidebar'), loadFolderIcons()]);
  if (!Array.isArray(channels) || !Array.isArray(folders)) return;
  const icons = (sidebar && sidebar.folderIcons) || {};
  const page = h('div.settings');
  page.append(h('header.content-head', h('div.titles', h('h1', t('Channels')), h('p', plural(channels.length, '{n} channel', '{n} channels'))),
    h('div.tools', h('button.chip.on', { type: 'button', onclick: () => addFromYouTube() }, icon('plus'), t('Add from YouTube')))));

  if (folders.length) {
    const section = h('section', h('h2', t('Folders')), h('p', t('A folder is a name on its channels. Give a channel one with Move to Folder, or when adding it.')));
    for (const folder of folders) {
      const inside = channels.filter((channel) => channel.folder === folder).length;
      section.appendChild(h('div.row',
        h('span.name', h('button.link-name', { type: 'button', onclick: () => show({ playlistID: null, scope: { type: 'folder', value: folder } }) }, folderIcon(icons[folder]), folder),
          h('small', plural(inside, '{n} channel', '{n} channels'))),
        h('div.buttons',
          h('button.small', { type: 'button', onclick: () => editFolder(folder, icons[folder]) }, t('Edit')),
          h('button.small.danger', { type: 'button', onclick: () => removeFolder(folder) }, t('Remove')))));
    }
    page.append(section);
  }

  const section = h('section', h('h2', t('Following')));
  if (!channels.length) {
    section.append(h('p', t('No channels yet. Add one with any YouTube link, or import an OPML file in Settings.')));
  } else {
    // With many channels, typing a few letters finds one.
    const rows = [];
    const apply = () => {
      const wanted = filterText.trim().toLowerCase();
      for (const { row, name } of rows) row.hidden = !!wanted && !name.includes(wanted);
    };
    if (channels.length > 8) {
      section.append(h('input.search.filter', { type: 'search', placeholder: t('Find a channel'), 'aria-label': t('Find a channel'), value: filterText, autocomplete: 'off', spellcheck: false,
        oninput(event) { filterText = event.target.value; apply(); } }));
    }
    for (const channel of channels) {
      const row = h('div.row',
        h('span.name.with-avatar', avatar(channel.title, channel.channelID, channel.avatarURL),
          h('span', h('button.link-name', { type: 'button', onclick: () => show({ playlistID: null, scope: { type: 'channel', value: channel.channelID }, show: 'all' }) }, channel.title),
            h('small', [channel.folder, channel.unwatched ? t('{n} unwatched', { n: channel.unwatched }) : null].filter(Boolean).join(' · ') || t('No folder')))),
        h('div.buttons',
          h('button.small', { type: 'button', onclick: (event) => moveToFolder(channel.channelID, event.currentTarget) }, t('Move to Folder')),
          // A feed link leads out of the app: never in a kid profile.
          gate.isKid() ? null : h('button.small', { type: 'button', onclick: () => copyText(`https://www.youtube.com/feeds/videos.xml?channel_id=${channel.channelID}`, { title: t('RSS Feed Link') }) }, t('Feed Link')),
          h('button.small.danger', { type: 'button', onclick: () => unsubscribe(channel) }, t('Unsubscribe'))));
      rows.push({ row, name: channel.title.toLowerCase() });
      section.appendChild(row);
    }
    apply();
  }
  page.append(section);
  const keep = container.scrollTop;
  container.replaceChildren(page);
  container.scrollTop = keep;
}

export async function unsubscribe(channel) {
  if (!(await gate.requireParent())) return false;
  // A channel whose name isn't known here is asked about without one.
  if (!(await confirm({ title: channel.title ? t('Unsubscribe from {name}?', { name: channel.title }) : t('Unsubscribe from this channel?'), message: t('Its videos leave your library. Videos in a playlist stay.'), ok: t('Unsubscribe'), danger: true }))) return false;
  await library('unsubscribe', channel.channelID);
  toast(channel.title ? t('Unsubscribed from {name}.', { name: channel.title }) : t('Unsubscribed.'));
  return true;
}

// Edit Folder: its name and its icon. Resolves with the folder's name afterwards,
// or null when nothing was saved.
export async function editFolder(folder, icon = null) {
  if (!(await gate.requireParent())) return null;
  await loadFolderIcons();
  const was = icon || 'folder';
  const saved = await folderDialog({ title: t('Edit Folder'), name: folder, icon: was, message: t('A name another folder has puts the two together.'),
    check: async ({ name, icon: chosen }) => {
      // The icon first: it goes with the name, and a folder merged into another keeps that one's.
      if (chosen !== was) { const answer = await library('setFolderIcon', folder, chosen); if (answer && answer.error) return t('Something went wrong.'); }
      if (name === folder) return null;
      const answer = await library('renameFolder', folder, name);
      return answer && answer.error ? t('Type a name.') : null;
    } });
  return saved ? saved.name : null;
}

export async function removeFolder(folder) {
  if (!(await gate.requireParent())) return false;
  if (!(await confirm({ title: t('Remove “{name}”?', { name: folder }), message: t('Its channels stay, without a folder.'), ok: t('Remove Folder'), danger: true }))) return false;
  await library('removeFolder', folder);
  return true;
}
