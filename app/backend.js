'use strict';
// The app's line to the RSSTube server, which holds the library and is the only
// thing that talks to YouTube. The app is its window and its player.
//
// Out of the box the app runs its own server: the program in bin/, started here on
// this machine alone (127.0.0.1, a port nobody else is told), with one user made
// for it. Nothing about that is visible: it is how the app keeps its library.
//
// Or it is connected to a server elsewhere (a home server), which then holds the
// library for every device in the house. The app is let in as the iPhone app is:
// the name and password of the server's page are traded for a key of this device's
// own (connection.json), which the server can take away. The password is never
// kept. Or without typing one: the app shows a code, and someone signed in to the
// server approves it.

const { spawn } = require('child_process');
const crypto = require('crypto');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { net } = require('electron');

// Where the server program is: packed with the app, or freshly built beside it.
function findProgram(root) {
  // RSSTUBE_SERVER names one outright: for running the Linux package's files on
  // another kind of machine, whose own build of the server is elsewhere.
  if (process.env.RSSTUBE_SERVER) return fs.existsSync(process.env.RSSTUBE_SERVER) ? process.env.RSSTUBE_SERVER : null;
  const candidates = [path.join(root, 'bin', 'rsstube-server'), path.join(root, 'server', 'target', 'release', 'rsstube-server'),
    path.join(root, 'server', 'target', 'debug', 'rsstube-server')];
  return candidates.find((candidate) => fs.existsSync(candidate)) || null;
}

class Backend {
  // directory: where the server keeps its file; null keeps nothing (a folder that
  // is deleted on the way out). onNotice(name, detail): what changed in the library.
  // onTrouble(what): the server elsewhere is 'unreachable', or this device was 'removed' there.
  constructor({ directory, root, onNotice = () => {}, onTrouble = () => {}, log = () => {} }) {
    this.onTrouble = onTrouble;
    this.temporary = directory ? null : fs.mkdtempSync(path.join(os.tmpdir(), 'rsstube-'));
    this.directory = directory ? path.join(directory, 'server') : this.temporary;
    this.program = findProgram(root);
    // Where a connection to a server elsewhere is remembered; never with --in-memory.
    this.connectionFile = directory ? path.join(directory, 'connection.json') : null;
    this.remote = null;      // {address, key, user}: connected to a server elsewhere
    this.linking = null;     // {address, secret}: a code is on screen, waiting to be approved
    this.last = null;        // {address, user}: the server used last, when no file remembers it
    this.onNotice = onNotice;
    this.log = log;
    this.child = null;
    this.address = null;
    this.key = null;
    this.running = false;
  }

  // Starts the server and signs in. Rejects when the program is missing or won't start.
  // `forceLocal` ignores a remembered server for this run (it couldn't be reached and
  // the person chose to carry on with this device's own library).
  async start({ forceLocal = false } = {}) {
    const remembered = forceLocal ? null : this.rememberedConnection();
    if (remembered) {
      this.address = remembered.address;
      this.key = remembered.key;
      let me;
      try { me = await this.request('GET', '/api/me'); } catch { throw Object.assign(new Error('unreachable'), { reason: 'unreachable', address: remembered.address }); }
      // The server took this device's key away, or forgot it.
      if (me.status === 401) { this.forgetConnection({ keepLast: true }); throw Object.assign(new Error('removed'), { reason: 'removed', address: remembered.address }); }
      if (me.status !== 200) throw Object.assign(new Error('unreachable'), { reason: 'unreachable', address: remembered.address });
      this.remote = { ...remembered, user: me.body.user.name };
    } else {
      await this.startLocal();
    }
    this.running = true;
    this.listen();
  }

  async startLocal() {
    if (!this.program) throw new Error('The server program is missing. Build it: cargo build --release --manifest-path server/Cargo.toml');
    fs.mkdirSync(this.directory, { recursive: true });
    this.remote = null;
    this.key = null;
    this.address = await this.launch();
    await this.signIn();
  }

  rememberedConnection() {
    if (!this.connectionFile) return null;
    try {
      const saved = JSON.parse(fs.readFileSync(this.connectionFile, 'utf8'));
      return saved && typeof saved.address === 'string' && typeof saved.key === 'string' ? saved : null;
    } catch {
      return null;
    }
  }

  // The key goes. `keepLast` leaves the address and the name, so signing in again
  // is only the password.
  forgetConnection({ keepLast = false } = {}) {
    if (!this.connectionFile) return;
    const last = keepLast ? this.lastConnection() : null;
    if (last) fs.writeFileSync(this.connectionFile, JSON.stringify(last), { mode: 0o600 });
    else fs.rmSync(this.connectionFile, { force: true });
  }

  // The server this device used last and who it was there: {address, user}, or null.
  lastConnection() {
    if (!this.connectionFile) return this.last;
    try {
      const saved = JSON.parse(fs.readFileSync(this.connectionFile, 'utf8'));
      return saved && typeof saved.address === 'string' ? { address: saved.address, user: typeof saved.user === 'string' ? saved.user : '' } : null;
    } catch {
      return null;
    }
  }

  // Where the library is: {mode: 'server', address, user}, or {mode: 'device', last}
  // with the server it was on before, if any.
  info() {
    return this.remote ? { mode: 'server', address: this.remote.address, user: this.remote.user } : { mode: 'device', last: this.lastConnection() };
  }

  // ---- Connecting to a server elsewhere

  // Finds the RSSTube server at `text` (as typed: "nas.local:8787"): {address}, or
  // {error: 'address' | 'unreachable' | 'notServer' | 'needsSetup'}.
  async connectFind(text) {
    let address;
    try {
      const typed = String(text || '').trim();
      const url = new URL(/^https?:\/\//i.test(typed) ? typed : 'http://' + typed);
      if (!url.hostname || !['http:', 'https:'].includes(url.protocol) || url.username || url.password) throw new Error('address');
      address = url.origin;
    } catch {
      return { error: 'address' };
    }
    let status;
    try { status = (await this.ask(address, 'GET', '/api/status')).body; } catch { return { error: 'unreachable' }; }
    if (!status || status.name !== 'RSSTube') return { error: 'notServer' };
    // Nobody could sign in or approve a code yet: the server has no user.
    if (status.needsSetup) return { error: 'needsSetup', url: address };
    return { address };
  }

  // A question to a server this device isn't on yet.
  async ask(address, method, route, body) {
    const response = await fetch(address + route, { method, body: body ? JSON.stringify(body) : undefined,
      headers: body ? { 'Content-Type': 'application/json' } : {}, signal: AbortSignal.timeout(8000) });
    let parsed = null;
    try { parsed = await response.json(); } catch { /* not JSON: an error page */ }
    return { status: response.status, body: parsed };
  }

  // Trades the name and password of the server's page for this device's own key:
  // {connected: true, user}, or {error: 'wrong' | 'wait' (with seconds) | 'tooMany'
  // | 'unreachable' | ...}. The password goes to the server and nowhere else. Once
  // connected the app holds the key, but still uses this device's library until
  // `connectFinish`.
  async connectSignIn(text, name, password) {
    const found = await this.connectFind(text);
    if (found.error) return found;
    let answer;
    try {
      answer = await this.ask(found.address, 'POST', '/api/sign-in', { name: String(name || '').trim(), password: String(password || ''), device: os.hostname() || 'RSSTube' });
    } catch {
      return { error: 'unreachable' };
    }
    const body = answer.body || {};
    if (answer.status === 429) return { error: 'wait', seconds: body.seconds || 30 };
    if (!body.key) return { error: body.error || 'unreachable' };
    const user = (body.user && body.user.name) || String(name).trim();
    this.linking = { address: found.address, key: body.key, user };
    return { connected: true, user, address: found.address };
  }

  // Asks the server at `text` for a code to show instead.
  // {code, url, expiresIn} or {error: as connectFind's | 'tooMany'}.
  async connectStart(text) {
    const found = await this.connectFind(text);
    if (found.error) return found;
    const address = found.address;
    let link;
    try { link = (await this.ask(address, 'POST', '/api/link/start', { device: os.hostname() || 'RSSTube' })).body; } catch { return { error: 'unreachable' }; }
    if (!link || !link.code) return { error: (link && link.error) || 'unreachable' };
    this.linking = { address, secret: link.secret };
    return { code: link.code, url: `${address}/#link=${link.code}`, address, expiresIn: link.expiresIn };
  }

  // Whether the code on screen was approved yet: {waiting: true}, {connected: true,
  // user}, or {error: 'expired'}. Once connected the app holds the key, but still
  // uses this device's library until `connectFinish`.
  async connectPoll() {
    if (!this.linking) return { error: 'expired' };
    let answer;
    try {
      const response = await fetch(this.linking.address + '/api/link/collect', { method: 'POST', body: JSON.stringify({ secret: this.linking.secret }), signal: AbortSignal.timeout(8000) });
      answer = await response.json();
    } catch {
      // A hiccup on the network: ask again.
      return { waiting: true };
    }
    if (answer && answer.waiting) return { waiting: true };
    if (!answer || !answer.key) { this.linking = null; return { error: 'expired' }; }
    this.linking = { ...this.linking, key: answer.key, user: answer.user.name };
    return { connected: true, user: answer.user.name };
  }

  // Backed out of. A key already handed over is given back, so the server doesn't
  // list a device that never came.
  connectCancel() {
    const linked = this.linking;
    this.linking = null;
    if (linked && linked.key) {
      fetch(linked.address + '/api/sign-out', { method: 'POST', body: '{}', headers: { Authorization: 'Bearer ' + linked.key, 'Content-Type': 'application/json' },
        signal: AbortSignal.timeout(8000) }).catch(() => { /* it ends by itself, unused */ });
    }
  }

  // Moves the app over to the server it was just let into. With `bring`, this
  // device's library goes with it, when the server's is still empty: {moved, brought}.
  async connectFinish(bring) {
    const linked = this.linking;
    if (!linked || !linked.key) return { error: 'expired' };
    const carried = bring ? await this.library('exportBackup') : null;
    this.linking = null;
    this.running = false;
    await this.stopLocal();
    this.address = linked.address;
    this.key = linked.key;
    this.remote = { address: linked.address, key: linked.key, user: linked.user };
    this.last = { address: linked.address, user: linked.user };
    if (this.connectionFile) fs.writeFileSync(this.connectionFile, JSON.stringify({ address: linked.address, key: linked.key, user: linked.user }), { mode: 0o600 });
    this.running = true;
    this.listen();
    let brought = false;
    if (carried) {
      const state = await this.library('state');
      // Never over a library that is already someone's.
      if (!state.hasChannels && state.profiles.length === 1 && !(await this.library('sidebar')).playlists.length) {
        brought = !(await this.library('importBackup', carried)).error;
      }
    }
    return { moved: true, brought };
  }

  // Back to this device's own library. The server is told to forget this device.
  async disconnect() {
    if (!this.remote) return;
    this.running = false;
    try { await this.request('POST', '/api/sign-out', {}); } catch { /* it can be removed on the server later */ }
    this.forgetConnection({ keepLast: true });
    await this.startLocal();
    this.running = true;
    this.listen();
  }

  launch() {
    return new Promise((resolve, reject) => {
      // --with-parent: it stops when this app is gone, however the app ended. Port 0:
      // any free one; it says which on its first line.
      const child = spawn(this.program, ['--data', this.directory, '--listen', '127.0.0.1:0', '--with-parent'], { stdio: ['pipe', 'pipe', 'pipe'] });
      this.child = child;
      let output = '';
      const timer = setTimeout(() => reject(new Error('The server did not start.')), 15_000);
      child.stdout.on('data', (chunk) => {
        output += chunk;
        const found = /on (http:\/\/127\.0\.0\.1:\d+)/.exec(output);
        if (found) { clearTimeout(timer); resolve(found[1]); }
      });
      child.stderr.on('data', (chunk) => this.log(String(chunk).trim()));
      child.on('error', (error) => { clearTimeout(timer); reject(error); });
      child.on('exit', (code) => {
        clearTimeout(timer);
        reject(new Error('The server stopped as it started (' + code + '). ' + output));
        // It stopped under a running app: start it again and carry on.
        if (this.running && !this.remote && this.child === child) this.restart();
      });
    });
  }

  async restart() {
    this.log('The server stopped; starting it again.');
    try {
      this.address = await this.launch();
      await this.signIn();
      // Whatever the screens show may be stale.
      this.onNotice('changed', 'library');
    } catch (error) {
      this.log('The server could not be started again: ' + error.message);
    }
  }

  // The app's own user on its own server: made on the first run, with a password
  // nobody needs to know, kept beside the library.
  async signIn() {
    const file = path.join(this.directory, 'local.json');
    let local = null;
    try { local = JSON.parse(fs.readFileSync(file, 'utf8')); } catch { /* the first run */ }
    if (local && local.key) {
      this.key = local.key;
      const me = await this.request('GET', '/api/me');
      if (me.status === 200) return;
    }
    if (!local || !local.password) local = { name: 'This device', password: crypto.randomBytes(24).toString('base64url') };
    const status = (await this.request('GET', '/api/status')).body;
    const answer = await this.request('POST', status.needsSetup ? '/api/setup' : '/api/sign-in',
      { name: local.name, password: local.password, device: os.hostname() || 'This device' });
    if (!answer.body || !answer.body.key) throw new Error('The server did not let the app in: ' + JSON.stringify(answer.body));
    this.key = answer.body.key;
    fs.writeFileSync(file, JSON.stringify({ ...local, key: this.key }), { mode: 0o600 });
  }

  async request(method, route, body) {
    const response = await fetch(this.address + route, {
      method, body: body === undefined ? undefined : JSON.stringify(body),
      headers: { ...(this.key ? { Authorization: 'Bearer ' + this.key } : {}), ...(body === undefined ? {} : { 'Content-Type': 'application/json' }) }
    });
    let parsed = null;
    try { parsed = await response.json(); } catch { /* not JSON: an error page */ }
    return { status: response.status, body: parsed };
  }

  // A file of a video the server holds (app/media.js), as it comes: Electron's own
  // request, which waits for as long as a paused player lets it.
  file(route, { headers = {}, signal } = {}) {
    return net.fetch(this.address + route, { headers: { ...headers, Authorization: 'Bearer ' + this.key }, signal, cache: 'no-store', credentials: 'omit' });
  }

  // The server elsewhere doesn't answer: tried a few times, a moment apart, before
  // the call fails. A home server restarting, or Wi-Fi waking up, is over by then.
  async patient(send) {
    for (let attempt = 0; ; attempt++) {
      try { return await send(); } catch (error) {
        if (!this.remote || attempt >= 3 || !this.running) throw error;
        await new Promise((resolve) => setTimeout(resolve, 1500));
      }
    }
  }

  async call(kind, method, values) {
    // On the way out the screens may still be asking. Those questions are never
    // answered: the window is closing, and an error would only be noise.
    const never = new Promise(() => {});
    if (!this.running) return never;
    let answer;
    try {
      answer = await this.patient(() => this.request('POST', `/api/${kind}/${method}`, values));
    } catch (error) {
      if (!this.running) return never;
      if (this.remote) this.onTrouble('unreachable');
      throw error;
    }
    // The key stopped working. This device's own server: sign in again, once (its
    // file was replaced). A server elsewhere: this device was removed there, the
    // password changed, or the key went unused for 30 days.
    if (answer.status === 401 && this.remote) { this.forgetConnection({ keepLast: true }); this.onTrouble('removed'); throw new Error(`${method}: this device was removed from the server`); }
    if (answer.status === 401) { await this.signIn(); answer = await this.request('POST', `/api/${kind}/${method}`, values); }
    if (answer.status !== 200) throw new Error(`${method}: ${answer.status} ${JSON.stringify(answer.body)}`);
    return answer.body.result;
  }

  // The calls the screens make, by name: see docs/SERVER.md.
  library(method, ...values) { return this.call('library', method, values); }
  rules(method, ...values) { return this.call('rules', method, values); }

  // Asks "anything new?" and is kept waiting until there is, for as long as the app runs.
  async listen() {
    // One listener at a time: moving to another server starts a new one, and the
    // old one, still waiting on its last question, must not carry on beside it.
    const mine = this.listener = (this.listener || 0) + 1;
    let cursor = null;
    while (this.running && mine === this.listener) {
      try {
        const answer = await this.request('GET', '/api/events' + (cursor === null ? '' : '?after=' + cursor));
        if (!this.running || mine !== this.listener) return;
        if (answer.status !== 200) throw new Error('events ' + answer.status);
        // Told to look at everything again, except the very first time, when
        // everything is about to be looked at anyway.
        if (answer.body.reset && cursor !== null) this.onNotice('changed', 'library');
        cursor = answer.body.cursor;
        for (const notice of answer.body.notices || []) this.onNotice(notice.name, notice.detail);
      } catch {
        // Between a stop and a restart: ask again in a moment.
        await new Promise((resolve) => setTimeout(resolve, 1000));
      }
    }
  }

  // On the way out: this device's own server is asked to stop, and waited for until
  // it has written everything.
  async stop() {
    this.running = false;
    await this.stopLocal();
    if (this.temporary) fs.rmSync(this.temporary, { recursive: true, force: true });
  }

  stopLocal() {
    const child = this.child;
    this.child = null;
    return new Promise((resolve) => {
      const finish = () => resolve();
      if (!child || child.exitCode !== null) return finish();
      child.once('exit', finish);
      child.kill('SIGTERM');
      // It should take a moment; if it hangs, the app still quits.
      setTimeout(() => { child.kill('SIGKILL'); finish(); }, 5000).unref();
    });
  }
}

module.exports = { Backend, findProgram };
