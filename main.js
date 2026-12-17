'use strict';
// The app's main process: the window, the line to the server that holds the library
// (the screens reach it only through the calls below), and the player's own browser
// session with its ad and tracker blocking.

// Steam's Game Mode starts every app with its own input method (GTK_IM_MODULE=Steam).
// Chromium then gets each typed character twice, as the key and again as the text the
// module commits, so "abc" arrives as "aabbcc". Without the module, the keys still
// come, from a keyboard or from Steam's on-screen one. Cleared before GTK starts.
for (const name of ['GTK_IM_MODULE', 'QT_IM_MODULE']) {
  if (/^steam$/i.test(process.env[name] || '')) delete process.env[name];
}

const { app, BrowserWindow, ipcMain, session, protocol, clipboard, powerSaveBlocker, screen, dialog } = require('electron');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { Backend } = require('./app/backend');
const { Lyrics } = require('./app/lyrics');
const { PhoneDoor } = require('./app/phone');
const { Updater, reasonNotTo } = require('./app/updater');
const { Gamepads } = require('./app/gamepads');
const { prepareVideo } = require('./app/graphics');
const media = require('./app/media');
const qr = require('./core/qr');
const phonePage = require('./core/phone');
const lyricsRules = require('./core/lyrics');
const languages = require('./core/language');

const argument = (name) => {
  const found = process.argv.find((value) => value === `--${name}` || value.startsWith(`--${name}=`));
  return found ? (found.includes('=') ? found.slice(found.indexOf('=') + 1) : true) : null;
};

// YouTube asks apps to name themselves in the referrer; without one the embed
// answers with error 153.
const REFERRER = 'https://work.myhappy.rsstube/';
const PLAYER_PARTITION = 'persist:player';
const PLAYER_HOSTS = /^https:\/\/(www\.|m\.)?(youtube\.com|youtube-nocookie\.com)\//;

// Layer one of the ad blocking: ad, ad-tracking and telemetry requests never leave
// the machine. Never block jnn-pa.googleapis.com or /js/th/: that's YouTube's bot
// check, and playback stops without it.
const BLOCKED = [
  /^https?:\/\/([^/]+\.)?doubleclick\.net\//,
  /^https?:\/\/([^/]+\.)?googlesyndication\.com\//,
  /^https?:\/\/([^/]+\.)?googleadservices\.com\//,
  /^https?:\/\/([^/]+\.)?google-analytics\.com\//,
  /^https?:\/\/([^/]+\.)?googletagmanager\.com\//,
  /^https?:\/\/([^/]+\.)?googletagservices\.com\//,
  /^https?:\/\/imasdk\.googleapis\.com\//,
  /^https?:\/\/([^/]+\.)?adservice\.google\./,
  /^https?:\/\/([^/]+\.)?youtube(-nocookie)?\.com\/api\/stats\/(ads|atr)/,
  /^https?:\/\/([^/]+\.)?youtube(-nocookie)?\.com\/pagead\//,
  /^https?:\/\/([^/]+\.)?youtube(-nocookie)?\.com\/ptracking/,
  /^https?:\/\/([^/]+\.)?youtube(-nocookie)?\.com\/get_midroll_/,
  /^https?:\/\/([^/]+\.)?youtube(-nocookie)?\.com\/youtubei\/v1\/log_event/,
  /^https?:\/\/([^/]+\.)?youtube(-nocookie)?\.com\/csi_204/,
  /^https?:\/\/play\.google\.com\/log/
];

// A video plays the moment its page loads, with sound, as a TV app should.
app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required');
// Video is unpacked on the graphics card that draws the screen (app/graphics.js).
prepareVideo(app, { log: (line) => console.error('[graphics]', line) });
// Videos a home server holds come to the interface through here (app/media.js).
media.registerScheme(protocol);
// To YouTube the player is plain Chrome on Linux, not "Electron".
app.userAgentFallback = `Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${process.versions.chrome.split('.')[0]}.0.0.0 Safari/537.36`;
if (argument('user-data')) app.setPath('userData', path.resolve(String(argument('user-data'))));

let window = null;
let backend = null;
let lyrics = null;
let awake = null;
let phone = null;
let updater = null;
let gamepads = null;

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('second-instance', () => { if (window) { window.show(); window.focus(); } });
  app.whenReady().then(start);
}

function send(channel, ...values) {
  if (window && !window.isDestroyed()) window.webContents.send(channel, ...values);
}

async function start() {
  // --in-memory keeps nothing: for trying things out and for the checks in scripts/.
  const folder = argument('in-memory') ? null : app.getPath('userData');
  backend = new Backend({ directory: folder, root: __dirname, onNotice: (name, detail) => send('library', name, detail),
    onTrouble: (what) => send('server', what), log: (line) => console.error('[server]', line) });
  if (!(await startBackend(folder))) return;
  lyrics = new Lyrics({ directory: argument('in-memory') ? null : app.getPath('userData'), version: app.getVersion() });
  updater = makeUpdater(folder);
  updater.cleanUp();
  await preparePlayerSession();
  protocol.handle(media.SCHEME, media.answerer({ fetch: (route, options) => backend.file(route, options), onLost: (videoID) => send('media', videoID) }));
  registerCalls();

  // On the TV the app is the whole screen; on a development machine it's a window.
  const windowed = argument('windowed') || process.platform !== 'linux';
  const display = screen.getPrimaryDisplay().workAreaSize;
  window = new BrowserWindow({
    width: Math.min(1600, display.width), height: Math.min(900, display.height),
    fullscreen: !windowed, autoHideMenuBar: true, backgroundColor: '#0b0b0f', show: false,
    title: 'RSSTube', icon: path.join(__dirname, 'ui', 'icon.png'),
    webPreferences: { preload: path.join(__dirname, 'preload.js'), contextIsolation: true, sandbox: true, webviewTag: true,
      additionalArguments: process.argv.filter((value) => value.startsWith('--debug-')) }
  });
  window.setMenuBarVisibility(false);
  window.once('ready-to-show', () => window.show());
  window.on('closed', () => { window = null; });
  // The interface is one local page; it never navigates and never opens windows.
  window.webContents.on('will-navigate', (event) => event.preventDefault());
  window.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  // Every controller, read from Linux itself (app/gamepads.js); elsewhere the
  // interface reads them through Chromium.
  gamepads = new Gamepads({ log: (line) => console.error('[controllers]', line),
    onChange: (id, actions) => send('gamepad', { id, actions, reading: gamepads.readingCount(), buttons: gamepads.buttons() }) });
  await window.loadFile(path.join(__dirname, 'ui', 'index.html'));
  gamepads.start();
  // Whether a newer RSSTube is out: a little after the start, then as the day goes
  // by (the updater asks GitHub once a day at most).
  setTimeout(() => updater.check(), 20_000);
  setInterval(() => updater.check(), 3 * 60 * 60 * 1000);
  // --debug-run=<script> drives the app from outside, for the checks in scripts/.
  // Its `library` is the server's calls by name, each a promise: library.channels().
  if (argument('debug-run')) {
    const library = new Proxy({}, { get: (target, method) => (...values) => backend.library(method, ...values) });
    require(path.resolve(String(argument('debug-run'))))({ app, window, library, lyrics });
  }
}

app.on('window-all-closed', () => app.quit());
app.on('will-quit', () => { if (gamepads) gamepads.stop(); });
// The app's language is the system's: the first one in its list that RSSTube speaks.
// Asked for once the app is ready, and then the same until it quits.
let spoken = null;
function language() {
  if (!spoken) {
    const asked = argument('debug-language');
    const code = languages.pick(typeof asked === 'string' ? [asked] : app.getPreferredSystemLanguages());
    spoken = { language: code, strings: languages.strings(code) };
  }
  return spoken;
}
// For what is asked before there is an interface. The interface has its own t().
const t = (text, values) => languages.speaker(language().strings)(text, values);

// Starts the line to the library: the server this device is connected to, or its
// own. A server elsewhere may be off, or may have removed this device: the person
// is asked what to do, in words that need no interface yet.
async function startBackend(folder) {
  for (let forceLocal = false; ;) {
    try {
      await backend.start({ forceLocal });
      if (folder && backend.info().mode === 'device') await carryOverLibrary(folder);
      return true;
    } catch (error) {
      if (error.reason === 'unreachable') {
        const choice = dialog.showMessageBoxSync({ type: 'warning', title: 'RSSTube', message: t('Can\'t reach your RSSTube server'),
          detail: t('{address} isn\'t answering. It may be off, or this device may be on another network.', { address: error.address }),
          buttons: [t('Try Again'), t('Use This Device for Now'), t('Quit')], defaultId: 0, cancelId: 2 });
        if (choice === 2) { app.exit(0); return false; }
        forceLocal = choice === 1;
        continue;
      }
      if (error.reason === 'removed') {
        dialog.showMessageBoxSync({ type: 'info', title: 'RSSTube', message: t('This device is signed out of your RSSTube server'),
          detail: t('{address} no longer knows it: it was removed there, the password changed, or it went unused for 30 days. RSSTube will use this device\'s own library. Sign in again in Settings, Library Storage.', { address: error.address }),
          buttons: [t('OK')] });
        continue;
      }
      dialog.showErrorBox('RSSTube', t('RSSTube could not start its library.') + '\n\n' + error.message);
      app.exit(1);
      return false;
    }
  }
}

// The app updates itself where install.sh put it (app/updater.js). The program that
// runs is in the folder it replaces, so that folder is the one that is updated.
// --debug-update=<version> plays a whole update against a made-up release in a
// folder of its own, to see it on a development machine.
function makeUpdater(folder) {
  const common = { version: app.getVersion(), settingsFile: folder ? path.join(folder, 'updates.json') : null,
    onChange: (status) => send('update', status), log: (line) => console.error('[update]', line) };
  if (argument('debug-update')) {
    const { fakeRelease } = require('./scripts/fake-release');
    const fake = fakeRelease({ root: fs.mkdtempSync(path.join(os.tmpdir(), 'rsstube-update-')), version: String(argument('debug-update')),
      installed: app.getVersion(), slow: 60 });
    return new Updater({ ...common, installDir: fake.installDir, arch: 'x64', fetch: fake.fetch, key: fake.key });
  }
  const installDir = path.dirname(process.execPath);
  return new Updater({ ...common, installDir, reason: reasonNotTo({ platform: process.platform, packaged: app.isPackaged, installDir }) });
}

// Quitting waits for the server to write what it hasn't written.
let stopped = false;
app.on('before-quit', (event) => {
  if (phone) phone.close();
  if (stopped || !backend) return;
  event.preventDefault();
  backend.stop().then(() => { stopped = true; app.quit(); });
});

// The library of versions before the server existed is one file, library.json. On
// the first run with a server it is handed over whole, once, and then set aside
// under another name: kept, never read again.
async function carryOverLibrary(folder) {
  const file = path.join(folder, 'library.json');
  if (!fs.existsSync(file)) return;
  const state = await backend.library('state');
  // Only into a library nothing has been done with yet.
  if (state.hasChannels || state.profiles.length > 1 || (await backend.library('sidebar')).playlists.length) return;
  const result = await backend.library('importBackup', fs.readFileSync(file, 'utf8'));
  if (result && result.error) { console.error('[library] the earlier library could not be read; it is left where it is'); return; }
  fs.renameSync(file, path.join(folder, 'library-before-server.json'));
}

// The player is a <webview> on YouTube's embed. It gets exactly one preload script
// and no way out: no new windows, no pages but YouTube's.
app.on('web-contents-created', (event, contents) => {
  contents.on('will-attach-webview', (attachEvent, preferences, parameters) => {
    if (!PLAYER_HOSTS.test(parameters.src || '')) { attachEvent.preventDefault(); return; }
    delete preferences.preloadURL;
    preferences.preload = path.join(__dirname, 'player-preload.js');
    preferences.nodeIntegration = false;
    // The preload wraps YouTube's own JSON.parse, so it has to share the page's world.
    preferences.contextIsolation = false;
    preferences.sandbox = true;
    parameters.partition = PLAYER_PARTITION;
  });
  if (contents.getType() === 'webview') {
    // --debug-player prints what the player's page says and where it goes.
    if (argument('debug-player')) {
      contents.on('console-message', (consoleEvent) => console.log('[player page]', String(consoleEvent.message).slice(0, 300)));
      contents.on('did-finish-load', () => console.log('[player] loaded', contents.getURL()));
      contents.on('did-fail-load', (failEvent, code, description, url) => console.log('[player] failed', code, description, url));
      contents.on('ipc-message-host', (ipcEvent, channel, message) => { if (message && message.type !== 'time') console.log('[player says]', JSON.stringify(message).slice(0, 300)); });
    }
    contents.setWindowOpenHandler(() => ({ action: 'deny' }));
    contents.on('will-navigate', (navigateEvent, url) => { if (!PLAYER_HOSTS.test(url)) navigateEvent.preventDefault(); });
  }
});

async function preparePlayerSession() {
  const player = session.fromPartition(PLAYER_PARTITION);
  // "Reject all" on YouTube's consent page, so nobody in the EU gets the consent wall.
  for (const domain of ['.youtube.com', '.youtube-nocookie.com']) {
    await player.cookies.set({ url: 'https://www' + domain, domain, name: 'SOCS', value: 'CAI', path: '/', secure: true,
      expirationDate: Date.now() / 1000 + 365 * 24 * 3600 }).catch(() => {});
  }
  player.webRequest.onBeforeRequest((details, respond) => {
    respond({ cancel: BLOCKED.some((pattern) => pattern.test(details.url)) });
  });
  player.setPermissionRequestHandler((contents, permission, respond) => respond(false));
}

// Where a file can go to or come from with only a controller: the home folder,
// Downloads, and any USB drive that's plugged in.
function places() {
  const home = os.homedir();
  const found = [{ name: t('Home'), directory: home }];
  const downloads = path.join(home, 'Downloads');
  if (fs.existsSync(downloads)) found.push({ name: t('Downloads'), directory: downloads });
  for (const root of [`/run/media/${os.userInfo().username}`, '/run/media', '/media', '/Volumes']) {
    let entries = [];
    try { entries = fs.readdirSync(root, { withFileTypes: true }); } catch { continue; }
    for (const entry of entries) {
      const directory = path.join(root, entry.name);
      if (!entry.isDirectory() && !entry.isSymbolicLink()) continue;
      if (found.some((place) => place.directory === directory) || directory === `/run/media/${os.userInfo().username}`) continue;
      found.push({ name: entry.name, directory, removable: true });
    }
  }
  return found;
}

function filesIn(extensions) {
  const result = [];
  for (const place of places()) {
    let entries = [];
    try { entries = fs.readdirSync(place.directory, { withFileTypes: true }); } catch { continue; }
    for (const entry of entries) {
      if (!entry.isFile() || entry.name.startsWith('.')) continue;
      if (!extensions.some((extension) => entry.name.toLowerCase().endsWith(extension))) continue;
      const file = path.join(place.directory, entry.name);
      try {
        const stats = fs.statSync(file);
        if (stats.size < 20 * 1024 * 1024) result.push({ name: entry.name, place: place.name, path: file, modifiedAt: stats.mtimeMs });
      } catch { /* unreadable: not offered */ }
    }
  }
  return result.sort((a, b) => b.modifiedAt - a.modifiedAt).slice(0, 40);
}

// The library calls the screens may make. Anything else is refused.
const LIBRARY_CALLS = new Set(['state', 'sidebar', 'list', 'setFilter', 'foldGroup', 'foldAllGroups', 'setSettings', 'setDevice', 'channels', 'folders', 'videoDTO',
  'createProfile', 'renameProfile', 'deleteProfile', 'switchProfile', 'setProfileOrder', 'setProfilePhoto', 'profilePhoto', 'setPlaylistOrder', 'setKid', 'setPIN', 'removePIN', 'checkPIN', 'setListOption',
  'keepVideosCount', 'olderVideos', 'setWatched', 'markAllWatched', 'setWatchLater', 'saveProgress', 'notePlayed', 'removeFromHistory', 'clearHistory', 'fillDetails',
  'subscribe', 'subscribeReference', 'unsubscribe', 'setFolder', 'renameFolder', 'removeFolder', 'setFolderIcon', 'refresh',
  'playlistPicker', 'allPlaylists', 'setMixSettings', 'saveAsPlaylist', 'createPlaylist', 'renamePlaylist', 'setPlaylistSettings', 'deletePlaylist', 'addItem', 'toggleItem', 'removeItem',
  'moveItem', 'refreshPlaylist', 'shareLink', 'sources', 'download', 'downloadPlaylist', 'setKeepsDownloaded', 'removeDownloads', 'downloads', 'activity', 'tryDownloadsAgain', 'stopDownloads', 'setDownloadQuality', 'lookup', 'addVideo', 'followPlaylist', 'saveMix', 'addShared', 'queue',
  'starterChannels', 'addStarterChannels']);
// The player's rules, which the server decides too.
const RULE_CALLS = ['resumePosition', 'skipTap', 'rowInClearView', 'folderIcons', 'chapters', 'songBreaks', 'timestamps', 'mathQuestion', 'parseCaptions', 'bestTrack', 'fitLyrics', 'lyricsTimingTracks'];

function registerCalls() {
  ipcMain.handle('library', async (event, method, ...values) => {
    if (!LIBRARY_CALLS.has(method)) throw new Error('Unknown call: ' + method);
    // Where this screen is and what it reads, which the server can't know.
    if (method === 'starterChannels') return backend.library(method, app.getLocaleCountryCode() || null, (app.getLocale() || '').split('-')[0] || null);
    return backend.library(method, ...values);
  });

  const calls = {
    info: () => ({ version: app.getVersion(), platform: process.platform, referrer: REFERRER, locale: app.getLocale(),
      dataFolder: argument('in-memory') ? null : app.getPath('userData') }),
    quit: () => app.quit(),
    toggleFullscreen: () => { if (window) window.setFullScreen(!window.isFullScreen()); },
    copy: (text) => clipboard.writeText(String(text)),
    paste: () => clipboard.readText(),
    // The screen must not dim or sleep while a video plays.
    keepAwake: (isOn) => {
      if (isOn && awake === null) awake = powerSaveBlocker.start('prevent-display-sleep');
      if (!isOn && awake !== null) { powerSaveBlocker.stop(awake); awake = null; }
    },
    // Settings, Controllers: what is read here, and how.
    controllers: () => ({ reading: gamepads.readingCount(), devices: gamepads.list(), buttons: gamepads.buttons() }),
    places: () => places(),
    findFiles: (extensions) => filesIn(extensions),
    // Files are this machine's; the server takes and gives their text.
    importOPML: (file) => backend.library('importOPML', fs.readFileSync(file, 'utf8')),
    importBackup: (file) => backend.library('importBackup', fs.readFileSync(file, 'utf8')),
    exportTo: async (directory, kind) => {
      if (!places().some((place) => place.directory === directory)) return { error: 'place' };
      const stamp = new Date().toISOString().slice(0, 10);
      const file = path.join(directory, kind === 'opml' ? `RSSTube-channels-${stamp}.opml` : `RSSTube-library-${stamp}.json`);
      try {
        fs.writeFileSync(file, await backend.library(kind === 'opml' ? 'exportOPML' : 'exportBackup'));
      } catch {
        return { error: 'write' };
      }
      return { file };
    },
    // Add from Phone: a door on the home network, open only while that screen is
    // up. The screen gets the address and its QR code; what a phone sends comes
    // back to it as 'phone' notices. The page speaks the TV's language.
    phoneOpen: async () => {
      if (phone) phone.close();
      const texts = { language: language().language };
      for (const key of Object.keys(phonePage.STRINGS)) texts[key] = t(phonePage.STRINGS[key]);
      phone = new PhoneDoor({
        strings: texts,
        onLinks: (links) => send('phone', { type: 'links', links }),
        onFile: async (xml) => {
          send('phone', { type: 'importing' });
          const result = await backend.library('importOPML', xml);
          send('phone', { type: 'imported', result });
          return result;
        }
      });
      const opened = await phone.open();
      return opened.error ? opened : { url: opened.url, code: qr.encode(opened.url) };
    },
    phoneClose: () => { if (phone) phone.close(); phone = null; },
    // Where the library is, and moving it: this device's own server, or one
    // elsewhere that this device signs in to, or is let into by a code (app/backend.js).
    serverInfo: () => backend.info(),
    serverSignIn: (address, name, password) => backend.connectSignIn(address, name, password),
    serverConnect: async (address) => {
      const started = await backend.connectStart(address);
      if (started.error) return started;
      // The address with the code in it, for a phone to open; too long for the
      // sizes of QR code made here, the code alone is typed.
      let code = null;
      try { code = qr.encode(started.url); } catch { /* typed instead */ }
      return { ...started, qr: code };
    },
    serverPoll: () => backend.connectPoll(),
    serverCancel: () => backend.connectCancel(),
    // The interface starts over on the other library.
    serverFinish: async (bring) => { const result = await backend.connectFinish(!!bring); if (result.moved) window.reload(); return result; },
    serverDisconnect: async () => { await backend.disconnect(); window.reload(); },
    // What the interface says, in the system's language: {language, strings}.
    language: () => language(),
    clearPlayerData: () => session.fromPartition(PLAYER_PARTITION).clearStorageData().then(preparePlayerSession),
    // Lyrics from LRCLIB. The library decides whether this profile and playlist may
    // ask at all, and what is sent; the player only adds the video's real length.
    lyrics: async (videoID, playlistID, duration) => {
      const request = await backend.library('lyricsRequest', videoID, playlistID || null);
      if (!request) return null;
      // The song YouTube's Music card names, read by the server and only when the
      // title found nothing. Asked of the library again, which still decides: null
      // (lyrics were turned off meanwhile) and a page that couldn't be read keep nothing.
      const named = async () => {
        const told = await backend.library('lyricsRequest', videoID, playlistID || null, { song: true });
        return !told ? { error: 'off' } : told.songError ? { error: told.songError } : { song: told.song || null };
      };
      return lyrics.lookup({ ...request, duration: duration > 0 ? duration : request.duration, named });
    },
    // The captions of a video the server holds, as YouTube's json3.
    heldCaptions: async (route) => {
      if (!media.CAPTIONS.test(route)) throw new Error('Not captions: ' + route);
      const answer = await backend.file(route).catch(() => null);
      return answer && answer.ok ? answer.json().catch(() => null) : null;
    },
    fitLyrics: (videoID, json) => lyrics.retime(videoID, json),
    lyricsChecked: (videoID, hadCaptions) => lyrics.noteTimingChecked(videoID, hadCaptions),
    preferCaptions: (videoID, prefers) => lyrics.setPrefersYouTube(videoID, prefers),
    lyricsSource: (found, hasCaptions, prefersYouTube) => lyricsRules.source(found, hasCaptions, prefersYouTube),
    lyricsTracks: (tracks) => lyricsRules.timingTracks(tracks).map((track) => track.index),
    // This app's own updates (app/updater.js): what there is, and doing it. Progress
    // and changes come to the screen as 'update' notices.
    updateStatus: () => updater.status(),
    updateCheck: () => updater.check({ force: true }),
    updateChecks: (on) => { updater.setChecks(!!on); return updater.check(); },
    updateDismiss: (version) => updater.dismiss(version),
    updateInstall: () => updater.install(),
    // The new app is in place: it starts, this one stops (writing what it hasn't).
    updateRestart: () => {
      if (updater.status().phase !== 'ready') return false;
      if (!argument('debug-update')) app.relaunch();
      app.quit();
      return true;
    },
    // For the checks in scripts/: a picture of the window as it is now.
    capture: async (file) => { fs.writeFileSync(file, (await window.webContents.capturePage()).toPNG()); return file; }
  };
  ipcMain.handle('app', (event, method, ...values) => {
    if (RULE_CALLS.includes(method)) return backend.rules(method, ...values);
    if (!Object.hasOwn(calls, method)) throw new Error('Unknown call: ' + method);
    return calls[method](...values);
  });
}
