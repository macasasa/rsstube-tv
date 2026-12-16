// For an admin: the videos this server keeps as files. What there is, what each
// takes, and which files in the import folder couldn't be taken in, and why.

import { h, t, ask, say, plural, fileSize } from './base.js';
import { confirm, alert } from './dialogs.js';

// Why a file in the import folder stays there.
const REASONS = {
  noID: t('Its name needs the video\'s ID in square brackets, like [jNQXAC9IVRw].'),
  notVideo: t('It isn\'t an MP4 video.'),
  codec: t('Not every app plays it. It has to be H.264 with AAC.'),
  indexLast: t('Its index is at the end, so it can\'t start right away. Save it again with “fast start”.'),
  held: t('The server has this already.'),
  noDetails: t('Waiting for YouTube to say what it is.'),
  noVideo: t('The server doesn\'t have the video it belongs to.'),
  unknownKind: t('The server doesn\'t know this kind of file.'),
  unreadable: t('It can\'t be read.')
};

const FOLDER = {
  none: t('This server has no folder for videos. Where it was installed, name one with RSSTUBE_MEDIA.'),
  missing: t('The folder for videos isn\'t there. Is its disk connected? Nothing is changed until it is back, and videos play from YouTube.'),
  refused: t('The server can\'t write to the folder for videos.')
};

export async function section(again) {
  const box = h('section', h('h2', t('Videos on This Server')));
  const status = await ask('GET', '/api/admin/media');
  if (status.error) { box.append(h('p.message.bad', say(status))); return box; }
  if (status.folder !== 'ready') { box.append(h('p', FOLDER[status.folder] || FOLDER.refused)); return box; }
  box.append(h('p', t('Everyone who has one of these in their library plays it from here, without YouTube. Put a video in the import folder to add it.')));
  for (const file of status.refused) box.append(h('div.row', h('span.name', h('span', file.name), h('small', REASONS[file.reason] || REASONS.unreadable))));
  if (!status.videos.length) return box;
  box.append(h('p', `${plural(status.videos.length, '{n} video', '{n} videos')} · ${fileSize(status.size)}`));
  for (const video of status.videos) {
    box.append(h('div.row',
      h('span.name', h('span', video.title, video.state === 'missing' ? h('span.tag', t('file missing')) : null), h('small', [video.channelTitle, `${video.height}p`, fileSize(video.size)].filter(Boolean).join(' · '))),
      h('div.buttons', h('button.small.danger', { type: 'button', async onclick() {
        if (!(await confirm({ title: t('Remove from the server?'), message: t('“{title}” is deleted from the server. It stays in every library and plays from YouTube.', { title: video.title }), ok: t('Remove'), danger: true }))) return;
        const answer = await ask('POST', '/api/admin/media/remove', { videoID: video.videoID });
        if (answer.error) await alert(t('That didn\'t work'), say(answer));
        again();
      } }, t('Remove')))));
  }
  return box;
}
