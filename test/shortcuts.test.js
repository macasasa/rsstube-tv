'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

const shortcuts = require('../core/shortcuts');

// Steam's shortcuts.vdf, written the way Steam writes it: a "shortcuts" map of
// numbered maps, each with an int32 appid, strings, and a nested "tags" map.
const text = (key, value) => Buffer.concat([Buffer.from([1]), Buffer.from(`${key}\0${value}\0`)]);
const number = (key, value) => {
  const bytes = Buffer.alloc(4);
  bytes.writeUInt32LE(value);
  return Buffer.concat([Buffer.from([2]), Buffer.from(`${key}\0`), bytes]);
};
const map = (key, ...fields) => Buffer.concat([Buffer.from([0]), Buffer.from(`${key}\0`), ...fields, Buffer.from([8])]);
const vdf = (...entries) => Buffer.concat([map('shortcuts', ...entries.map((entry, index) => map(String(index),
  number('appid', entry.appId), text(entry.oldKeys ? 'appname' : 'AppName', entry.name), text(entry.oldKeys ? 'exe' : 'Exe', entry.exe),
  text('StartDir', '"/home/deck/"'), number('IsHidden', 0), map('tags', text('0', 'favorite'))))), Buffer.from([8])]);

const PROGRAM = '/home/deck/Applications/RSSTube/RSSTube';
const OTHER = { appId: 2_222_222_222, name: 'Emulator', exe: '"/usr/bin/emulator"' };
const OURS = { appId: 3_456_789_012, name: 'RSSTube', exe: `"${PROGRAM}"` };

test('steam shortcuts: the list, and the one that is ours', () => {
  const file = vdf(OTHER, OURS);
  assert.deepEqual(shortcuts.list(file), [OTHER, OURS]);
  // An ID above two billion is stored as a negative int32; the file name needs it unsigned.
  assert.equal(shortcuts.find(file, { program: PROGRAM, name: 'RSSTube' }).appId, 3_456_789_012);
  // Found by its program even when the person renamed it in Steam, and by name when
  // it was installed somewhere else.
  assert.equal(shortcuts.find(vdf({ ...OURS, name: 'YouTube' }), { program: PROGRAM, name: 'RSSTube' }).appId, OURS.appId);
  assert.equal(shortcuts.find(vdf({ ...OURS, exe: '"/elsewhere/RSSTube"' }), { program: PROGRAM, name: 'RSSTube' }).appId, OURS.appId);
  assert.equal(shortcuts.find(vdf({ ...OURS, oldKeys: true }), { program: PROGRAM, name: 'RSSTube' }).appId, OURS.appId);
  assert.equal(shortcuts.find(vdf(OTHER), { program: PROGRAM, name: 'RSSTube' }), null);
  assert.deepEqual(shortcuts.artworkFiles(7), { capsule: '7p.png', header: '7.png', hero: '7_hero.png', logo: '7_logo.png' });
});

test('steam shortcuts: a damaged or foreign file is an empty list', () => {
  const file = vdf(OTHER, OURS);
  assert.deepEqual(shortcuts.list(file.subarray(0, file.length - 9)), []);
  assert.deepEqual(shortcuts.list(Buffer.alloc(0)), []);
  assert.deepEqual(shortcuts.list(Buffer.from('"shortcuts" { }')), []);
  assert.deepEqual(shortcuts.list(Buffer.concat([map('other'), Buffer.from([8])])), []);
});

test('steam artwork: every picture exists at the size Steam asks for', () => {
  const size = (file) => {
    const bytes = fs.readFileSync(path.join(__dirname, '..', file));
    assert.equal(bytes.toString('latin1', 1, 4), 'PNG', file);
    return [bytes.readUInt32BE(16), bytes.readUInt32BE(20)];
  };
  assert.deepEqual(size('steam/capsule.png'), [600, 900]);
  assert.deepEqual(size('steam/header.png'), [920, 430]);
  assert.deepEqual(size('steam/hero.png'), [3840, 1240]);
  assert.equal(size('steam/logo.png')[0], 1280);
  assert.deepEqual(size('ui/icon.png'), [512, 512]);
});

test('steam artwork: copied into the account that has the shortcut, under its ID', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'rsstube-steam-'));
  const config = (account) => path.join(root, 'userdata', account, 'config');
  const script = path.join(__dirname, '..', 'steam', 'apply-art.js');
  const run = () => spawnSync(process.execPath, [script, PROGRAM], { env: { ...process.env, STEAM_ROOT: root } }).status;
  try {
    // No Steam at all, then an account without the shortcut: nothing to do yet.
    assert.equal(run(), 1);
    for (const account of ['1001', '1002']) fs.mkdirSync(config(account), { recursive: true });
    fs.writeFileSync(path.join(config('1001'), 'shortcuts.vdf'), vdf(OTHER));
    assert.equal(run(), 1);
    fs.writeFileSync(path.join(config('1002'), 'shortcuts.vdf'), vdf(OTHER, OURS));
    assert.equal(run(), 0);
    assert.ok(!fs.existsSync(path.join(config('1001'), 'grid')));
    assert.deepEqual(fs.readdirSync(path.join(config('1002'), 'grid')).sort(),
      ['3456789012.png', '3456789012_hero.png', '3456789012_logo.png', '3456789012p.png']);
    assert.deepEqual(fs.readFileSync(path.join(config('1002'), 'grid', '3456789012p.png')),
      fs.readFileSync(path.join(__dirname, '..', 'steam', 'capsule.png')));
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('steam shortcuts: one added to a list keeps the others byte for byte', () => {
  const before = vdf(OTHER);
  const { file, appId } = shortcuts.add(before, { name: 'RSSTube', program: PROGRAM, icon: '/icon.png' });
  // Steam's own rule for a shortcut's ID: the checksum of the quoted program and the
  // name, top bit set (the value Steam gives "/home/deck/Applications/RSSTube/RSSTube").
  assert.equal(appId, shortcuts.appIdFor(`"${PROGRAM}"`, 'RSSTube'));
  assert.ok(appId >= 0x80000000);
  assert.deepEqual(file.subarray(0, before.length - 2), before.subarray(0, before.length - 2));
  assert.deepEqual(shortcuts.list(file), [OTHER, { appId, name: 'RSSTube', exe: `"${PROGRAM}"` }]);
  assert.equal(shortcuts.find(file, { program: PROGRAM, name: 'RSSTube' }).appId, appId);
  // Numbered after the highest one there, even with a gap.
  const gap = Buffer.concat([map('shortcuts', map('0', number('appid', 1), text('AppName', 'A'), text('Exe', '"/a"')),
    map('5', number('appid', 2), text('AppName', 'B'), text('Exe', '"/b"'))), Buffer.from([8])]);
  const added = shortcuts.add(gap, { name: 'RSSTube', program: PROGRAM });
  assert.ok(added.file.includes(Buffer.from('\x006\x00', 'latin1')));
  assert.equal(shortcuts.list(added.file).length, 3);
});

test('steam shortcuts: a first one makes the file; a foreign file is left alone', () => {
  for (const nothing of [null, Buffer.alloc(0)]) {
    const { file, appId } = shortcuts.add(nothing, { name: 'RSSTube', program: PROGRAM });
    assert.deepEqual(shortcuts.list(file), [{ appId, name: 'RSSTube', exe: `"${PROGRAM}"` }]);
  }
  const full = vdf(OTHER);
  assert.equal(shortcuts.add(full.subarray(0, full.length - 3), { name: 'RSSTube', program: PROGRAM }), null);
  assert.equal(shortcuts.add(Buffer.from('"shortcuts" { }'), { name: 'RSSTube', program: PROGRAM }), null);
  assert.equal(shortcuts.add(Buffer.concat([map('other'), Buffer.from([8])]), { name: 'RSSTube', program: PROGRAM }), null);
});

test('steam: --add writes the shortcut into each signed-in account, once, and its artwork', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'rsstube-steam-'));
  const config = (account) => path.join(root, 'userdata', account, 'config');
  const script = path.join(__dirname, '..', 'steam', 'apply-art.js');
  const run = (...extra) => spawnSync(process.execPath, [script, PROGRAM, ...extra], { env: { ...process.env, STEAM_ROOT: root } }).status;
  try {
    // Steam installed but nobody signed in yet: nowhere to add it.
    fs.mkdirSync(path.join(root, 'userdata', '0'), { recursive: true });
    assert.equal(run('--add'), 1);
    assert.ok(!fs.existsSync(path.join(root, 'userdata', '0', 'config', 'shortcuts.vdf')));
    // One account with other shortcuts, one with none at all.
    fs.mkdirSync(config('1001'), { recursive: true });
    fs.writeFileSync(path.join(config('1001'), 'shortcuts.vdf'), vdf(OTHER));
    fs.mkdirSync(path.join(root, 'userdata', '1002'), { recursive: true });
    assert.equal(run('--add'), 0);
    const appId = shortcuts.appIdFor(`"${PROGRAM}"`, 'RSSTube');
    for (const account of ['1001', '1002']) {
      const file = fs.readFileSync(path.join(config(account), 'shortcuts.vdf'));
      assert.equal(shortcuts.find(file, { program: PROGRAM, name: 'RSSTube' }).appId, appId);
      assert.ok(fs.existsSync(path.join(config(account), 'grid', `${appId}p.png`)));
    }
    assert.deepEqual(fs.readFileSync(path.join(config('1001'), 'shortcuts.vdf.before-rsstube')), vdf(OTHER));
    // Again (an update): nothing added twice.
    assert.equal(run('--add'), 0);
    assert.equal(shortcuts.list(fs.readFileSync(path.join(config('1001'), 'shortcuts.vdf'))).length, 2);
    // A file this can't read is left as it was.
    fs.writeFileSync(path.join(config('1002'), 'shortcuts.vdf'), 'not steam');
    run('--add');
    assert.equal(fs.readFileSync(path.join(config('1002'), 'shortcuts.vdf'), 'utf8'), 'not steam');
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
