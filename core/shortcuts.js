'use strict';
// Steam keeps the programs a person added by hand ("Non-Steam games") in a binary
// file, userdata/<account>/config/shortcuts.vdf. Reading it gives the ID Steam made
// up for RSSTube, which is the name its artwork files must carry.
//
// The format is Valve's binary key-values: a map is a run of fields ending in 0x08,
// and a field is a type byte, a NUL-ended key, then a value by type: 0x00 a nested
// map, 0x01 a NUL-ended string, 0x02 four bytes, little-endian.

const MAP = 0x00, STRING = 0x01, INT32 = 0x02, END = 0x08;

function parse(buffer) {
  let at = 0;
  const text = () => {
    const end = buffer.indexOf(0, at);
    if (end < 0) throw new Error('unfinished text');
    const value = buffer.toString('utf8', at, end);
    at = end + 1;
    return value;
  };
  const map = () => {
    const fields = {};
    for (;;) {
      if (at >= buffer.length) throw new Error('unfinished map');
      const type = buffer[at++];
      if (type === END) return fields;
      // Steam has spelled keys both "AppName" and "appname" over the years.
      const key = text().toLowerCase();
      if (type === MAP) fields[key] = map();
      else if (type === STRING) fields[key] = text();
      else if (type === INT32) { fields[key] = buffer.readUInt32LE(at); at += 4; }
      else throw new Error(`unknown field type ${type}`);
    }
  };
  return map();
}

// Every shortcut in the file as { appId, name, exe }; an empty list for a file that
// is missing its ending or isn't this format at all (never a throw: the caller is an
// installer that must carry on).
function list(buffer) {
  let entries;
  try { entries = parse(buffer).shortcuts; } catch { return []; }
  if (!entries || typeof entries !== 'object') return [];
  return Object.values(entries)
    .filter((entry) => entry && typeof entry === 'object' && Number.isInteger(entry.appid))
    .map((entry) => ({ appId: entry.appid, name: String(entry.appname ?? ''), exe: String(entry.exe ?? '') }));
}

// The shortcut that starts `program` (a full path; Steam stores it in quotes), or
// else one with the app's name.
function find(buffer, { program, name }) {
  const shortcuts = list(buffer);
  const unquoted = (exe) => exe.replace(/^"|"$/g, '');
  return shortcuts.find((shortcut) => program && unquoted(shortcut.exe) === program)
    || shortcuts.find((shortcut) => shortcut.name === name) || null;
}

// The names Steam looks for in userdata/<account>/config/grid.
function artworkFiles(appId) {
  return { capsule: `${appId}p.png`, header: `${appId}.png`, hero: `${appId}_hero.png`, logo: `${appId}_logo.png` };
}

const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc32 = (text) => {
  let c = 0xffffffff;
  for (const byte of Buffer.from(text, 'utf8')) c = CRC_TABLE[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};

// The ID Steam itself gives a shortcut it adds: a checksum of the quoted program and
// the name, with the top bit set. Using Steam's own rule keeps the artwork's file
// names the same as if the person had added RSSTube by hand.
function appIdFor(exe, name) {
  return (crc32(exe + name) | 0x80000000) >>> 0;
}

const field = {
  text: (key, value) => Buffer.concat([Buffer.from([STRING]), Buffer.from(`${key}\0${value}\0`, 'utf8')]),
  number: (key, value) => {
    const bytes = Buffer.alloc(4);
    bytes.writeUInt32LE(value >>> 0);
    return Buffer.concat([Buffer.from([INT32]), Buffer.from(`${key}\0`, 'utf8'), bytes]);
  },
  map: (key, ...fields) => Buffer.concat([Buffer.from([MAP]), Buffer.from(`${key}\0`, 'utf8'), ...fields, Buffer.from([END])])
};

// The file with one more shortcut, as Steam writes one: { name, program, icon } in,
// { file, appId } out. Steam must be closed (it rewrites the file when it quits, from
// what it had in memory). The shortcuts already there are kept byte for byte: the new
// one goes in just before the file's two closing marks. A file that isn't Steam's
// format is never rewritten: null.
function add(buffer, { name, program, icon }) {
  const exe = `"${program}"`;
  const startDir = `"${program.slice(0, program.lastIndexOf('/') + 1)}"`;
  const appId = appIdFor(exe, name);
  const entry = (index) => field.map(String(index),
    field.number('appid', appId), field.text('AppName', name), field.text('Exe', exe), field.text('StartDir', startDir),
    field.text('icon', icon || ''), field.text('ShortcutPath', ''), field.text('LaunchOptions', ''),
    field.number('IsHidden', 0), field.number('AllowDesktopConfig', 1), field.number('AllowOverlay', 1),
    field.number('OpenVR', 0), field.number('Devkit', 0), field.text('DevkitGameID', ''),
    field.number('DevkitOverrideAppID', 0), field.number('LastPlayTime', 0), field.text('FlatpakAppID', ''),
    field.map('tags'));
  if (!buffer || buffer.length === 0) {
    return { file: Buffer.concat([field.map('shortcuts', entry(0)), Buffer.from([END])]), appId };
  }
  let root;
  try { root = parse(buffer); } catch { return null; }
  const keys = root && Object.keys(root);
  const entries = root && root.shortcuts;
  // Only the file Steam makes: one "shortcuts" map, then the end of the file.
  if (!keys || keys.length !== 1 || !entries || typeof entries !== 'object') return null;
  if (buffer.length < 2 || buffer[buffer.length - 1] !== END || buffer[buffer.length - 2] !== END) return null;
  const next = Object.keys(entries).reduce((most, key) => (/^\d+$/.test(key) ? Math.max(most, Number(key) + 1) : most), 0);
  const file = Buffer.concat([buffer.subarray(0, buffer.length - 2), entry(next), buffer.subarray(buffer.length - 2)]);
  return { file, appId };
}

module.exports = { list, find, artworkFiles, add, appIdFor };
