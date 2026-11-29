'use strict';
// The app updating itself, on a machine where install.sh put it: it hears of a
// newer release, and when the person says so, downloads it, checks it, puts it in
// place of the running app and starts it again. The library is in another folder
// (~/.config/RSSTube) and is never touched.
//
// What it asks: GitHub, for the newest release of this project (a fixed address,
// carrying nothing), at most once a day and never once turned off; and the release's
// own files when an update is chosen. A download is installed only when the
// release's SHA256SUMS carries the release key's signature and the archive matches
// it (core/updates.js).
//
// The swap is two renames in the folder that holds the app: the running app moves
// aside to .RSSTube-old, the new one takes its name. Linux keeps running what is
// already open, so the app goes on until it restarts; the old copy is deleted on the
// next start. A failure on the way leaves the app as it was.

const crypto = require('crypto');
const { execFile } = require('child_process');
const fs = require('fs');
const path = require('path');
const rules = require('../core/updates');

const DAY = 24 * 60 * 60 * 1000;
// After no answer (offline, GitHub busy): sooner, but not on every look.
const AGAIN_AFTER_FAILURE = 60 * 60 * 1000;
// The archive is about 110 MB; anything far past that isn't the app.
const LARGEST_ARCHIVE = 1024 * 1024 * 1024;
const LARGEST_TEXT = 256 * 1024;

class Updater {
  // installDir: the app's own folder (where the RSSTube program is). reason: why
  // this copy can't update itself (null when it can). settingsFile: where the
  // person's choices are kept (null: memory only). key: the release key's public
  // half (the tests sign with their own).
  constructor({ installDir, version, arch = process.arch, reason = null, settingsFile = null, fetch: fetcher = fetch,
    now = Date.now, key = rules.RELEASE_KEY, onChange = () => {}, log = () => {} }) {
    Object.assign(this, { installDir, version, arch, reason, settingsFile, fetch: fetcher, now, key, onChange, log });
    this.parent = installDir ? path.dirname(installDir) : null;
    this.settings = this.readSettings();
    this.askAfter = 0;
    this.newest = null;     // the newest release as last heard: core/updates readRelease
    this.checked = false;   // GitHub answered at least once
    this.phase = 'idle';    // idle, checking, downloading, installing, ready, failed
    this.progress = 0;      // 0..1 while downloading
    this.error = null;      // why the last update failed
  }

  get supported() { return !this.reason; }

  // ---- What the person chose

  readSettings() {
    try {
      const saved = JSON.parse(fs.readFileSync(this.settingsFile, 'utf8'));
      return { checks: saved.checks !== false, dismissed: typeof saved.dismissed === 'string' ? saved.dismissed : null };
    } catch {
      return { checks: true, dismissed: null };
    }
  }

  saveSettings() {
    if (!this.settingsFile) return;
    try {
      fs.writeFileSync(this.settingsFile + '.tmp', JSON.stringify(this.settings));
      fs.renameSync(this.settingsFile + '.tmp', this.settingsFile);
    } catch { /* a read-only disk: it holds for this run */ }
  }

  setChecks(on) {
    this.settings.checks = !!on;
    if (on) this.askAfter = 0; else this.newest = null;
    this.saveSettings();
    this.changed();
  }

  // "Don't show again" for this version: the next one is shown.
  dismiss(version) {
    if (!rules.numbers(version)) return false;
    this.settings.dismissed = String(version).replace(/^v/, '');
    this.saveSettings();
    this.changed();
    return true;
  }

  // ---- What there is

  status() {
    const available = this.newest && rules.isNewer(this.newest.version, this.version) ? this.newest : null;
    return {
      supported: this.supported, reason: this.reason, version: this.version, checks: this.settings.checks, checked: this.checked,
      available: available ? { version: available.version, notes: available.notes, size: available.size } : null,
      dismissed: !!available && this.settings.dismissed === available.version,
      phase: this.phase, progress: this.progress, error: this.error
    };
  }

  changed() { this.onChange(this.status()); }

  // Asks GitHub for the newest release, unless it was asked within the day (or
  // within the hour after no answer). `force`: asked for by hand.
  async check({ force = false } = {}) {
    if (!this.supported || !this.settings.checks) return this.status();
    if (!force && this.now() < this.askAfter) return this.status();
    if (this.phase !== 'idle' && this.phase !== 'failed') return this.status();
    this.askAfter = this.now() + AGAIN_AFTER_FAILURE;
    let release = null;
    try {
      const response = await this.fetch(rules.NEWEST_RELEASE, {
        headers: { Accept: 'application/vnd.github+json', 'User-Agent': 'RSSTube' }, redirect: 'error', signal: AbortSignal.timeout(15_000) });
      if (response.ok) release = rules.readRelease(await this.text(response), this.arch);
    } catch (error) {
      this.log('newest release: ' + error.message);
    }
    if (release) {
      this.newest = release;
      this.checked = true;
      this.askAfter = this.now() + DAY;
    }
    this.changed();
    return this.status();
  }

  // ---- Updating

  // Downloads the newest release, checks it, and puts it in place. Resolves with the
  // status: phase 'ready' (restart to use it) or 'failed' with `error`: offline, busy,
  // signature (not signed by the release key), damaged, space, write, none.
  async install() {
    if (!this.supported) return this.status();
    if (this.phase === 'downloading' || this.phase === 'installing' || this.phase === 'ready') return this.status();
    const release = this.status().available ? this.newest : null;
    if (!release) return this.fail('none');
    const work = path.join(this.parent, '.RSSTube-update');
    try {
      this.phase = 'downloading';
      this.progress = 0;
      this.error = null;
      this.changed();
      fs.rmSync(work, { recursive: true, force: true });
      fs.mkdirSync(work, { recursive: true });

      // The list of files and its signature first: nothing big is fetched for a
      // release the key didn't sign.
      const sums = await this.download(release.files.sums, null, LARGEST_TEXT);
      const signature = await this.download(release.files.signature, null, LARGEST_TEXT);
      if (!rules.signedByRelease(sums, signature.toString('utf8'), this.key)) throw coded('signature');
      const name = rules.archiveName(this.arch);
      const expected = rules.sumFor(sums.toString('utf8'), name);
      if (!expected) throw coded('signature');
      const archive = path.join(work, name);
      const actual = await this.download(release.files.archive, archive, LARGEST_ARCHIVE, release.size);
      if (actual !== expected) throw coded('damaged');

      this.phase = 'installing';
      this.changed();
      const unpacked = path.join(work, 'unpacked');
      fs.mkdirSync(unpacked);
      await run('tar', ['-xzf', archive, '-C', unpacked]);
      fs.rmSync(archive, { force: true });
      const fresh = path.join(unpacked, `RSSTube-linux-${this.arch}`);
      // What came out is this app, and the version the release says it is.
      let packaged = null;
      try { packaged = JSON.parse(fs.readFileSync(path.join(fresh, 'resources', 'app', 'package.json'), 'utf8')); } catch { /* checked below */ }
      if (!fs.existsSync(path.join(fresh, 'RSSTube')) || !packaged || packaged.version !== release.version) throw coded('damaged');

      this.swap(fresh);
      fs.rmSync(work, { recursive: true, force: true });
      this.phase = 'ready';
      this.progress = 1;
      this.changed();
      return this.status();
    } catch (error) {
      fs.rmSync(work, { recursive: true, force: true });
      this.log('update: ' + error.message);
      return this.fail(error.code === 'ENOSPC' ? 'space' : error.code && /^E[A-Z]+$/.test(error.code) ? 'write' : error.code || 'offline');
    }
  }

  fail(code) {
    this.phase = 'failed';
    this.error = code;
    this.progress = 0;
    this.changed();
    return this.status();
  }

  // The new app takes the running one's place: the running one is moved aside first,
  // and moved back if the new one can't be put there.
  swap(fresh) {
    const old = path.join(this.parent, '.RSSTube-old');
    fs.rmSync(old, { recursive: true, force: true });
    fs.renameSync(this.installDir, old);
    try {
      fs.renameSync(fresh, this.installDir);
    } catch (error) {
      fs.renameSync(old, this.installDir);
      throw error;
    }
  }

  // What an earlier update left beside the app: the copy it replaced, a download
  // cut off. Called at start, when nothing of them runs any more.
  cleanUp() {
    if (!this.supported) return;
    for (const name of ['.RSSTube-old', '.RSSTube-update']) fs.rmSync(path.join(this.parent, name), { recursive: true, force: true });
  }

  // One file: to `file` (answers its SHA-256, reporting progress against `size`), or
  // into memory (answers the bytes). Never more than `limit` bytes.
  async download(address, file, limit, size = 0) {
    let response;
    try {
      response = await this.fetch(address, { headers: { 'User-Agent': 'RSSTube' }, signal: AbortSignal.timeout(file ? 30 * 60_000 : 30_000) });
    } catch {
      throw coded('offline');
    }
    if (response.status === 429 || response.status >= 500) throw coded('busy');
    if (!response.ok || !response.body) throw coded(file ? 'damaged' : 'signature');
    const total = Number(response.headers.get('content-length')) || size || 0;
    if (total > limit) throw coded('damaged');
    const hash = crypto.createHash('sha256');
    const parts = [];
    const out = file ? fs.openSync(file, 'w') : null;
    let received = 0;
    let told = 0;
    try {
      for await (const chunk of response.body) {
        received += chunk.length;
        if (received > limit) throw coded('damaged');
        if (out !== null) { fs.writeSync(out, chunk); hash.update(chunk); } else parts.push(Buffer.from(chunk));
        // Said a hundred times at most: each is a message to the screen.
        if (file && total && received / total - told >= 0.01) { told = received / total; this.progress = Math.min(1, told); this.changed(); }
      }
    } catch (error) {
      throw error.code ? error : coded('offline');
    } finally {
      if (out !== null) fs.closeSync(out);
    }
    return file ? hash.digest('hex') : Buffer.concat(parts);
  }

  async text(response) {
    const bytes = Buffer.from(await response.arrayBuffer());
    if (bytes.length > LARGEST_TEXT) throw new Error('answer too large');
    return bytes.toString('utf8');
  }
}

function coded(code) { return Object.assign(new Error(code), { code }); }

function run(program, args) {
  return new Promise((resolve, reject) => {
    execFile(program, args, { maxBuffer: 1024 * 1024 }, (error) => (error ? reject(coded(error.code === 'ENOSPC' ? 'space' : 'damaged')) : resolve()));
  });
}

// Why the copy that runs from `installDir` can't update itself, or null when it can:
// it is the Linux app from a release (packaged), and the folder that holds it is
// the person's to write (install.sh puts it in ~/Applications).
function reasonNotTo({ platform, packaged, installDir }) {
  if (platform !== 'linux' || !packaged) return 'development';
  try {
    fs.accessSync(path.dirname(installDir), fs.constants.W_OK);
    fs.accessSync(installDir, fs.constants.W_OK);
  } catch {
    return 'notWritable';
  }
  return null;
}

module.exports = { Updater, reasonNotTo };
