'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { answerer, CAPTIONS } = require('../app/media');

const ask = (url, headers = {}, signal = undefined) => ({ url, method: 'GET', headers: new Headers(headers), signal });
const VIDEO = 'rsstube-media://server/jNQXAC9IVRw/video';

function server(answers) {
  const asked = [], lost = [];
  const answer = answerer({ onLost: (id) => lost.push(id), wait: async () => {}, fetch: async (path, options) => {
    asked.push([path, options.headers.Range || null]);
    const next = answers.length > 1 ? answers.shift() : answers[0];
    if (next instanceof Error) throw next;
    return new Response(next === 204 ? null : 'x', { status: next });
  } });
  return { answer, asked, lost };
}

test('a part of a held video is asked of the server as the player asked for it', async () => {
  const { answer, asked, lost } = server([206]);
  assert.equal((await answer(ask(VIDEO, { range: 'bytes=100-' }))).status, 206);
  assert.equal((await answer(ask('rsstube-media://server/jNQXAC9IVRw/thumbnail'))).status, 206);
  assert.equal((await answer(ask('rsstube-media://server/jNQXAC9IVRw/video-high'))).status, 206);
  assert.deepEqual(asked, [['/media/jNQXAC9IVRw/video', 'bytes=100-'], ['/media/jNQXAC9IVRw/thumbnail', null], ['/media/jNQXAC9IVRw/video-high', null]]);
  assert.deepEqual(lost, []);
});

test('nothing but a video\'s own files can be asked for', async () => {
  const { answer, asked } = server([200]);
  for (const url of ['rsstube-media://server/api/me', 'rsstube-media://server/jNQXAC9IVRw/../../api/me', 'rsstube-media://elsewhere/jNQXAC9IVRw/video',
    'rsstube-media://server/jNQXAC9IVRw/captions/1', 'rsstube-media://server/jNQXAC9IVRw/video/more', 'rsstube-media://server/%2e%2e/video']) {
    assert.equal((await answer(ask(url))).status, 404, url);
  }
  assert.deepEqual(asked, []);
  assert.ok(CAPTIONS.test('/media/jNQXAC9IVRw/captions/12'));
  for (const path of ['/media/jNQXAC9IVRw/captions/1/../../x', '/api/me', '/media/jNQXAC9IVRw/video']) assert.ok(!CAPTIONS.test(path), path);
});

test('a file that is gone is said at once, a hiccup is asked again', async () => {
  const gone = server([404]);
  await gone.answer(ask(VIDEO));
  assert.deepEqual(gone.lost, ['jNQXAC9IVRw']);
  const hiccup = server([new Error('network'), new Error('network'), 206]);
  assert.equal((await hiccup.answer(ask(VIDEO))).status, 206);
  assert.deepEqual(hiccup.lost, []);
  const off = server([new Error('network')]);
  assert.equal((await off.answer(ask(VIDEO))).status, 502);
  assert.deepEqual([off.asked.length, off.lost], [3, ['jNQXAC9IVRw']]);
  const past = server([416]);
  await past.answer(ask(VIDEO));
  assert.deepEqual(past.lost, []);
  // A missing picture says nothing about the video.
  const picture = server([404]);
  await picture.answer(ask('rsstube-media://server/jNQXAC9IVRw/thumbnail'));
  assert.deepEqual(picture.lost, []);
});

test('a player that went away is not a lost video', async () => {
  const controller = new AbortController();
  controller.abort();
  const { answer, asked, lost } = server([new Error('aborted')]);
  await answer(ask(VIDEO, {}, controller.signal));
  assert.deepEqual([asked.length, lost], [1, []]);
});
