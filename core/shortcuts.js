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

module.exports = { list, find, artworkFiles };
