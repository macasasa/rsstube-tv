'use strict';
// Gives RSSTube its pictures in the Steam library: copies the ones next to this file
// into every Steam account's artwork folder, under the ID Steam gave the shortcut.
// install.sh runs it with the app's own program (ELECTRON_RUN_AS_NODE), so the
// machine needs nothing installed:
//   apply-art.js <the program Steam starts>
// Ends with 0 when the pictures are in place, 1 when Steam has no RSSTube shortcut yet.
const fs = require('fs');
const os = require('os');
const path = require('path');
const shortcuts = require('../core/shortcuts');

const program = process.argv[2] || '';
// STEAM_ROOT is for trying this out against a made-up folder.
const roots = process.env.STEAM_ROOT ? [process.env.STEAM_ROOT]
  : [path.join(os.homedir(), '.local', 'share', 'Steam'), path.join(os.homedir(), '.steam', 'steam')];

const read = (file) => { try { return fs.readFileSync(file); } catch { return null; } };
const accounts = (root) => { try { return fs.readdirSync(path.join(root, 'userdata')); } catch { return []; } };

let applied = 0;
const seen = new Set();
for (const root of roots) {
  for (const account of accounts(root)) {
    const config = path.join(root, 'userdata', account, 'config');
    // ~/.steam/steam is usually a link to the other root: one account, once.
    let real;
    try { real = fs.realpathSync(config); } catch { continue; }
    if (seen.has(real)) continue;
    seen.add(real);
    const file = read(path.join(config, 'shortcuts.vdf'));
    const shortcut = file && shortcuts.find(file, { program, name: 'RSSTube' });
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
