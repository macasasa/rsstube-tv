'use strict';
// Gives RSSTube its pictures in the Steam library: copies the ones next to this file
// into every Steam account's artwork folder, under the ID Steam gave the shortcut.
// install.sh runs it with the app's own program (ELECTRON_RUN_AS_NODE), so the
// machine needs nothing installed:
//   apply-art.js <the program Steam starts> [--add]
// --add first writes the shortcut itself into an account that has none: for a Linux
// without SteamOS's helper, and only while Steam is closed (install.sh checks), since
// Steam rewrites the file from memory when it quits. The file as it was is kept
// beside it once, as shortcuts.vdf.before-rsstube.
// Ends with 0 when the pictures are in place, 1 when Steam has no RSSTube shortcut yet.
const fs = require('fs');
const os = require('os');
const path = require('path');
const shortcuts = require('../core/shortcuts');

const program = process.argv[2] || '';
const adding = process.argv.includes('--add');
// STEAM_ROOT is for trying this out against a made-up folder.
const roots = process.env.STEAM_ROOT ? [process.env.STEAM_ROOT]
  : [path.join(os.homedir(), '.local', 'share', 'Steam'), path.join(os.homedir(), '.steam', 'steam')];

const read = (file) => { try { return fs.readFileSync(file); } catch { return null; } };
// A signed-in account's folder is its number; "0" is Steam before anyone signed in.
const accounts = (root) => {
  try { return fs.readdirSync(path.join(root, 'userdata')).filter((name) => /^\d+$/.test(name) && name !== '0'); } catch { return []; }
};

// Writes RSSTube into the account's list; the new shortcut, or null when the file
// isn't one this can safely add to.
function addShortcut(config) {
  const file = path.join(config, 'shortcuts.vdf');
  const before = read(file);
  const icon = path.join(path.dirname(program), 'resources', 'app', 'ui', 'icon.png');
  const added = shortcuts.add(before, { name: 'RSSTube', program, icon });
  if (!added) return null;
  if (before && !fs.existsSync(`${file}.before-rsstube`)) fs.writeFileSync(`${file}.before-rsstube`, before);
  // A whole file or none: written beside it, then put in its place.
  fs.writeFileSync(`${file}.rsstube-new`, added.file);
  fs.renameSync(`${file}.rsstube-new`, file);
  return shortcuts.find(added.file, { program, name: 'RSSTube' });
}

let applied = 0;
const seen = new Set();
for (const root of roots) {
  for (const account of accounts(root)) {
    const config = path.join(root, 'userdata', account, 'config');
    // ~/.steam/steam is usually a link to the other root: one account, once.
    let real;
    try { real = fs.realpathSync(path.join(root, 'userdata', account)); } catch { continue; }
    if (seen.has(real)) continue;
    seen.add(real);
    const file = read(path.join(config, 'shortcuts.vdf'));
    let shortcut = file && shortcuts.find(file, { program, name: 'RSSTube' });
    if (!shortcut && adding) {
      fs.mkdirSync(config, { recursive: true });
      shortcut = addShortcut(config);
    }
    if (!shortcut) continue;
    const grid = path.join(config, 'grid');
    fs.mkdirSync(grid, { recursive: true });
    for (const [picture, name] of Object.entries(shortcuts.artworkFiles(shortcut.appId))) {
      fs.copyFileSync(path.join(__dirname, `${picture}.png`), path.join(grid, name));
    }
    applied += 1;
  }
}
process.exit(applied ? 0 : 1);
