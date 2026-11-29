'use strict';
// A made-up release of a made-up RSSTube, for trying the updater without GitHub:
// an installed app (version 0.3.0) in <root>/Applications/RSSTube, and a release of
// `version` served by a fake GitHub, signed with a key made here. Used by
// test/updates.test.js, and by `--debug-update=<version>` to see the whole update
// on screen on a development machine.
const crypto = require('crypto');
const { execFileSync } = require('child_process');
const fs = require('fs');
const path = require('path');
const { NEWEST_RELEASE } = require('../core/updates');

const TAG_BASE = 'https://github.com/macasasa/rsstube-tv/releases/download/';

// `inside`: the version the app in the archive says it is, when it isn't the release's.
function fakeRelease({ root, version = '9.9.9', inside = version, installed = '0.3.0', sign = true, damage = false, notes = null, slow = 0 }) {
  const apps = path.join(root, 'Applications');
  const installDir = path.join(apps, 'RSSTube');
  const app = (folder, appVersion) => {
    fs.mkdirSync(path.join(folder, 'resources', 'app'), { recursive: true });
    fs.writeFileSync(path.join(folder, 'RSSTube'), '#!/bin/sh\necho ' + appVersion + '\n', { mode: 0o755 });
    fs.writeFileSync(path.join(folder, 'resources', 'app', 'package.json'), JSON.stringify({ version: appVersion }));
  };
  app(installDir, installed);
  const built = path.join(root, 'built');
  app(path.join(built, 'RSSTube-linux-x64'), inside);
  // Something to download, so progress has steps to show.
  if (slow) fs.writeFileSync(path.join(built, 'RSSTube-linux-x64', 'weight'), crypto.randomBytes(4 * 1024 * 1024));
  const archive = path.join(root, 'RSSTube-linux-x64.tar.gz');
  execFileSync('tar', ['-czf', archive, '-C', built, 'RSSTube-linux-x64'], { env: { ...process.env, COPYFILE_DISABLE: '1' } });
  fs.rmSync(built, { recursive: true, force: true });
  const bytes = fs.readFileSync(archive);
  fs.rmSync(archive);
  const sums = Buffer.from(`${crypto.createHash('sha256').update(bytes).digest('hex')}  RSSTube-linux-x64.tar.gz\n`);
  const { privateKey, publicKey } = crypto.generateKeyPairSync('ed25519');
  const signer = sign ? privateKey : crypto.generateKeyPairSync('ed25519').privateKey;
  const files = {
    'RSSTube-linux-x64.tar.gz': damage ? Buffer.concat([bytes, Buffer.from('x')]) : bytes,
    SHA256SUMS: sums,
    'SHA256SUMS.sig': Buffer.from(crypto.sign(null, sums, signer).toString('base64') + '\n')
  };
  const downloads = `${TAG_BASE}v${version}/`;
  const asked = [];
  const answer = {
    tag_name: 'v' + version, draft: false, prerelease: false,
    body: notes || '- Updates from inside the app\r\n- Something else\r\n\r\nBuilt by the Release workflow from 0123abc.\r\n',
    assets: Object.keys(files).map((name) => ({ name, size: files[name].length, browser_download_url: downloads + name }))
  };
  // A body that arrives in pieces, `slow` ms apart, as a real download does.
  const body = (buffer) => (slow ? new ReadableStream({ async start(controller) {
    for (let at = 0; at < buffer.length; at += 128 * 1024) {
      controller.enqueue(buffer.subarray(at, at + 128 * 1024));
      await new Promise((resolve) => setTimeout(resolve, slow));
    }
    controller.close();
  } }) : buffer);
  const fetch = async (address) => {
    asked.push(address);
    if (address === NEWEST_RELEASE) return new Response(JSON.stringify(answer));
    const name = address.startsWith(downloads) ? address.slice(downloads.length) : null;
    return name && files[name] ? new Response(body(files[name]), { headers: { 'content-length': String(files[name].length) } }) : new Response('', { status: 404 });
  };
  return { apps, installDir, fetch, asked, key: publicKey.export({ type: 'spki', format: 'der' }).toString('base64') };
}

module.exports = { fakeRelease };
