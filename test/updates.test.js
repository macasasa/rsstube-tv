'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('crypto');
const fs = require('fs');
const os = require('os');
const path = require('path');

const rules = require('../core/updates');
const { Updater, reasonNotTo } = require('../app/updater');
const { fakeRelease } = require('../scripts/fake-release');

const TAG = 'v9.9.9';
const DOWNLOADS = `https://github.com/macasasa/rsstube-tv/releases/download/${TAG}/`;
const asset = (name, size = 10) => ({ name, size, browser_download_url: DOWNLOADS + name });
const release = (overrides = {}) => ({
  tag_name: TAG, draft: false, prerelease: false,
  body: '- Updates from inside the app\r\n- Something else\r\n\r\nBuilt by the Release workflow from 0123abc.\r\n',
  assets: [asset('RSSTube-linux-x64.tar.gz', 1234), asset('install.sh'), asset('SHA256SUMS'), asset('SHA256SUMS.sig')],
  ...overrides
});

test('updates: versions are compared as numbers', () => {
  assert.deepEqual(rules.numbers('v12.0.7'), [12, 0, 7]);
  for (const notOne of ['', 'v', '1.2', '1.2.3.4', '0.3.0-beta', 'latest', null]) assert.equal(rules.numbers(notOne), null, String(notOne));
  assert.ok(rules.isNewer('0.10.0', '0.9.9'), 'by number, not by letter');
  assert.ok(rules.isNewer('v1.0.0', '0.99.99'));
  assert.ok(!rules.isNewer('0.3.0', '0.3.0') && !rules.isNewer('0.2.9', '0.3.0') && !rules.isNewer('nightly', '0.3.0'));
});

test('updates: a release is read from GitHub\'s answer, and only this project\'s files are taken', () => {
  const read = rules.readRelease(JSON.stringify(release()), 'x64');
  assert.deepEqual(read, { version: '9.9.9', notes: '- Updates from inside the app\n- Something else', size: 1234,
    files: { archive: DOWNLOADS + 'RSSTube-linux-x64.tar.gz', sums: DOWNLOADS + 'SHA256SUMS', signature: DOWNLOADS + 'SHA256SUMS.sig' } });
  assert.equal(rules.readRelease(release(), 'arm64'), null, 'no app for this machine');
  assert.equal(rules.readRelease(release({ draft: true }), 'x64'), null);
  assert.equal(rules.readRelease(release({ prerelease: true }), 'x64'), null);
  assert.equal(rules.readRelease(release({ tag_name: 'nightly' }), 'x64'), null);
  assert.equal(rules.readRelease(release({ assets: release().assets.filter((item) => item.name !== 'SHA256SUMS.sig') }), 'x64'), null, 'an unsigned release');
  // An answer that points a file elsewhere is not taken, whatever it says.
  const elsewhere = release({ assets: [{ name: 'RSSTube-linux-x64.tar.gz', browser_download_url: 'https://example.com/RSSTube-linux-x64.tar.gz' }, asset('SHA256SUMS'), asset('SHA256SUMS.sig')] });
  assert.equal(rules.readRelease(elsewhere, 'x64'), null);
  assert.equal(rules.readRelease('<html>', 'x64'), null);
  assert.equal(rules.notes('Built by the Release workflow from abc.'), '');
  assert.equal([...rules.notes('é'.repeat(5000))].length, 4001, 'cut at a letter, with a mark that it was');
});

test('updates: only the release key\'s signature is taken', () => {
  const { privateKey, publicKey } = crypto.generateKeyPairSync('ed25519');
  const key = publicKey.export({ type: 'spki', format: 'der' }).toString('base64');
  const sums = Buffer.from('a'.repeat(64) + '  RSSTube-linux-x64.tar.gz\n');
  const signature = crypto.sign(null, sums, privateKey).toString('base64');
  assert.ok(rules.signedByRelease(sums, signature, key));
  assert.ok(rules.signedByRelease(sums, signature + '\n', key), 'the file ends with a newline');
  assert.ok(!rules.signedByRelease(Buffer.from(sums.toString().replace('a', 'b')), signature, key), 'a changed list');
  assert.ok(!rules.signedByRelease(sums, signature), 'another key: the real release key never signed this');
  assert.ok(!rules.signedByRelease(sums, 'not a signature', key));
  assert.equal(rules.sumFor(sums.toString(), 'RSSTube-linux-x64.tar.gz'), 'a'.repeat(64));
  assert.equal(rules.sumFor(sums.toString(), 'install.sh'), null);
  // The key in the app is a real Ed25519 public key.
  assert.equal(crypto.createPublicKey({ key: Buffer.from(rules.RELEASE_KEY, 'base64'), format: 'der', type: 'spki' }).asymmetricKeyType, 'ed25519');
});

// A whole update on this machine: a made-up release of a made-up app, signed with a
// key of the test's own, served by a made-up GitHub (scripts/fake-release.js).
function world(options = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'rsstube-update-'));
  const fake = fakeRelease({ root, ...options });
  const changes = [];
  const updater = new Updater({ installDir: fake.installDir, version: '0.3.0', arch: 'x64', settingsFile: path.join(root, 'updates.json'), fetch: fake.fetch,
    key: fake.key, onChange: (status) => changes.push(status) });
  const installed = () => fs.readFileSync(path.join(fake.installDir, 'RSSTube'), 'utf8').trim().split(' ').pop();
  return { root, apps: fake.apps, installDir: fake.installDir, updater, asked: fake.asked, changes, installed, done: () => fs.rmSync(root, { recursive: true, force: true }) };
}

test('updates: a signed release is downloaded, checked and put in place of the app', async () => {
  const w = world();
  try {
    let status = await w.updater.check();
    assert.deepEqual(status.available, { version: '9.9.9', notes: '- Updates from inside the app\n- Something else', size: status.available.size });
    assert.equal(status.dismissed, false);
    await w.updater.check();
    assert.equal(w.asked.length, 1, 'GitHub is asked once a day, not on every look');
    status = await w.updater.install();
    assert.equal(status.phase, 'ready', status.error);
    assert.equal(w.installed(), '9.9.9', 'the new app is where the old one was');
    assert.ok(fs.existsSync(path.join(w.apps, '.RSSTube-old', 'RSSTube')), 'the running app was moved aside, not deleted');
    assert.ok(!fs.existsSync(path.join(w.apps, '.RSSTube-update')), 'nothing of the download is left');
    assert.ok(w.changes.some((change) => change.phase === 'downloading' && change.progress > 0), 'progress was told');
    // The next start lets the old copy go.
    w.updater.cleanUp();
    assert.deepEqual(fs.readdirSync(w.apps), ['RSSTube']);
  } finally { w.done(); }
});

test('updates: a release the key didn\'t sign, or a damaged download, leaves the app as it was', async () => {
  for (const [options, error] of [[{ sign: false }, 'signature'], [{ damage: true }, 'damaged'], [{ inside: '9.9.8' }, 'damaged']]) {
    const w = world(options);
    try {
      await w.updater.check();
      const status = await w.updater.install();
      assert.deepEqual([status.phase, status.error], ['failed', error], JSON.stringify(options));
      assert.equal(w.installed(), '0.3.0');
      assert.deepEqual(fs.readdirSync(w.apps), ['RSSTube'], 'nothing is left beside it');
      if (error === 'signature') assert.ok(!w.asked.some((address) => address.endsWith('.tar.gz')), 'the archive isn\'t even fetched');
    } finally { w.done(); }
  }
});

test('updates: the person\'s choices are kept, and a turned-off check asks nobody', async () => {
  const w = world();
  try {
    await w.updater.check();
    assert.ok(w.updater.dismiss('9.9.9'));
    assert.equal(w.updater.status().dismissed, true);
    assert.ok(!w.updater.dismiss('the newest'));
    w.updater.setChecks(false);
    const again = new Updater({ installDir: w.installDir, version: '0.3.0', settingsFile: path.join(w.root, 'updates.json'), fetch: () => { throw new Error('asked'); } });
    assert.deepEqual([again.status().checks, (await again.check({ force: true })).available], [false, null]);
    // Nothing to update to: no download starts.
    assert.equal((await again.install()).error, 'none');
  } finally { w.done(); }
});

test('updates: only a release build in a folder of the person\'s own updates itself', () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'rsstube-where-'));
  try {
    fs.mkdirSync(path.join(folder, 'RSSTube'));
    assert.equal(reasonNotTo({ platform: 'darwin', packaged: true, installDir: path.join(folder, 'RSSTube') }), 'development');
    assert.equal(reasonNotTo({ platform: 'linux', packaged: false, installDir: path.join(folder, 'RSSTube') }), 'development');
    assert.equal(reasonNotTo({ platform: 'linux', packaged: true, installDir: path.join(folder, 'RSSTube') }), null);
    assert.equal(reasonNotTo({ platform: 'linux', packaged: true, installDir: path.join(folder, 'missing') }), 'notWritable');
    const updater = new Updater({ installDir: '/opt/RSSTube', version: '0.3.0', reason: 'notWritable', fetch: () => { throw new Error('asked'); } });
    updater.cleanUp();
    assert.equal(updater.status().supported, false);
  } finally { fs.rmSync(folder, { recursive: true, force: true }); }
});

test('updates: the signing script refuses a key the app doesn\'t carry', () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'rsstube-sign-'));
  try {
    fs.writeFileSync(path.join(folder, 'SHA256SUMS'), 'a'.repeat(64) + '  x\n');
    const sign = (key) => require('child_process').spawnSync(process.execPath, [path.join(__dirname, '..', 'scripts', 'sign-release.js'), folder],
      { env: { ...process.env, RELEASE_SIGNING_KEY: key }, encoding: 'utf8' });
    assert.match(sign('').stderr, /REFUSED: no signing key/);
    const other = crypto.generateKeyPairSync('ed25519').privateKey.export({ type: 'pkcs8', format: 'pem' });
    assert.match(sign(other).stderr, /REFUSED: .* not the key/);
    assert.ok(!fs.existsSync(path.join(folder, 'SHA256SUMS.sig')));
  } finally { fs.rmSync(folder, { recursive: true, force: true }); }
});
