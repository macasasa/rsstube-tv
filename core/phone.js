'use strict';
// Add from Phone: the TV shows a QR code, a phone on the same network opens the
// address in it, and gets one small page from this app to paste links into or send
// a channel file from. Here: which of the machine's addresses a phone can reach,
// and that page. The server that hands it out is app/phone.js.

// Networks a phone is never on: containers, virtual machines, VPN tunnels.
const NOT_HOME = /^(docker|veth|br-|virbr|vmnet|vboxnet|tun|tap|utun|wg|tailscale|zt|llw|awdl|bridge)/i;

// How likely an address is the home network's: the usual home ranges first.
function rank(address) {
  const [a, b] = address.split('.').map(Number);
  if (a === 192 && b === 168) return 0;
  if (a === 10) return 1;
  if (a === 172 && b >= 16 && b <= 31) return 2;
  return 3;
}

// The IPv4 address to put in the QR code, from os.networkInterfaces(); null when
// the machine is on no network.
function address(interfaces) {
  const found = [];
  for (const [name, entries] of Object.entries(interfaces || {})) {
    for (const entry of entries || []) {
      const isIPv4 = entry.family === 'IPv4' || entry.family === 4;
      // 169.254 is what a machine gives itself when no router answered.
      if (!isIPv4 || entry.internal || entry.address.startsWith('169.254.')) continue;
      found.push({ address: entry.address, order: (NOT_HOME.test(name) ? 10 : 0) + rank(entry.address) });
    }
  }
  found.sort((a, b) => a.order - b.order);
  return found.length ? found[0].address : null;
}

// What the page says. main.js passes these through t(), so the page is translated
// with everything else, into the TV's language. A phrase with a number has two
// forms, and the page picks by the language's own counting.
const STRINGS = {
  title: 'Add to RSSTube',
  intro: 'Paste YouTube links: channels, videos, playlists, or a playlist shared from RSSTube. One per line.',
  placeholder: 'youtube.com/@…',
  send: 'Send to TV',
  fileTitle: 'Channels from another reader',
  fileIntro: 'Send an OPML file. In RSSTube on iPhone: Settings, Export OPML, Save to Files.',
  file: 'Choose a File',
  sending: 'Sending…',
  sentOne: 'Sent. Answer on the TV.',
  sentMany: '{n} links sent. Answer on the TV.',
  unreadOne: '{n} line had no YouTube link.',
  unread: '{n} lines had no YouTube link.',
  none: 'No YouTube link found.',
  importing: 'Adding the channels…',
  importedOne: '{n} channel added.',
  imported: '{n} channels added.',
  skippedOne: '{n} entry wasn\'t a YouTube channel.',
  skipped: '{n} entries weren\'t YouTube channels.',
  badFile: 'This file couldn\'t be read.',
  tooBig: 'This is too large to send.',
  gone: 'The TV stopped listening. Open Add from Phone there again.'
};

const escape = (text) => String(text).replace(/[&<>"']/g, (character) => `&#${character.charCodeAt(0)};`);

// The whole page: no pictures, no outside files, one script (allowed by `nonce`).
// `strings.language` is the language the strings are in, "de".
function page(strings, nonce) {
  const s = { ...STRINGS, ...strings };
  s.language = /^[a-z]{2}$/.test(s.language || '') ? s.language : 'en';
  // "<" is escaped so no text can end the script element early.
  const json = JSON.stringify(s).replace(/</g, '\\u003c');
  return `<!doctype html>
<html lang="${s.language}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escape(s.title)}</title>
<style nonce="${nonce}">
  :root { color-scheme: dark; }
  * { box-sizing: border-box; }
  body { margin: 0; padding: 1.25rem; background: #0b0b0f; color: #f4f4f7; font: 17px/1.4 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; }
  main { max-width: 34rem; margin: 0 auto; display: flex; flex-direction: column; gap: 0.9rem; }
  h1 { margin: 0.4rem 0 0; font-size: 1.5rem; }
  h2 { margin: 1.2rem 0 0; font-size: 1.1rem; }
  p { margin: 0; color: #a0a0b2; }
  textarea { width: 100%; min-height: 9rem; padding: 0.8rem; border-radius: 0.7rem; border: 2px solid #2c2c38; background: #16161d; color: inherit; font: inherit; }
  textarea:focus { outline: none; border-color: #fff; }
  button, label.button { display: block; width: 100%; padding: 0.9rem; border: 0; border-radius: 99rem; background: #E5312A; color: #fff; font: inherit; font-weight: 700; text-align: center; }
  label.button { background: #20202a; }
  button:disabled { opacity: 0.5; }
  input[type=file] { position: absolute; width: 1px; height: 1px; opacity: 0; }
  #status { min-height: 1.5rem; color: #f4f4f7; font-weight: 600; }
  #status.problem { color: #ff6b7f; }
</style>
</head>
<body>
<main>
  <h1>${escape(s.title)}</h1>
  <p>${escape(s.intro)}</p>
  <textarea id="links" placeholder="${escape(s.placeholder)}" autocapitalize="off" autocorrect="off" spellcheck="false"></textarea>
  <button id="send">${escape(s.send)}</button>
  <p id="status" role="status"></p>
  <h2>${escape(s.fileTitle)}</h2>
  <p>${escape(s.fileIntro)}</p>
  <label class="button">${escape(s.file)}<input id="file" type="file" accept=".opml,.xml,text/xml,application/xml,text/x-opml"></label>
</main>
<script nonce="${nonce}">
  const s = ${json};
  const fill = (text, values) => text.replace(/\\{(\\w+)\\}/g, (whole, key) => (key in values ? values[key] : whole));
  // One or many, as the language counts; Japanese puts nothing between sentences.
  const counts = new Intl.PluralRules(s.language);
  const plural = (n, one, many) => fill(counts.select(n) === 'one' ? one : many, { n });
  const sentences = (...parts) => parts.filter(Boolean).join(s.language === 'ja' ? '' : ' ');
  const status = document.getElementById('status');
  const say = (text, isProblem) => { status.textContent = text; status.className = isProblem ? 'problem' : ''; };
  const links = document.getElementById('links');
  const button = document.getElementById('send');
  const here = location.pathname.replace(/\\/$/, '');
  // One request; a TV that has closed the screen no longer answers at all.
  async function post(path, body) {
    let response;
    try { response = await fetch(here + path, { method: 'POST', body, headers: { 'Content-Type': 'text/plain' } }); } catch { return { error: 'gone' }; }
    if (response.status === 413) return { error: 'tooBig' };
    if (!response.ok) return { error: 'gone' };
    return response.json();
  }
  button.addEventListener('click', async () => {
    if (!links.value.trim()) return;
    button.disabled = true;
    say(s.sending);
    const result = await post('/links', links.value);
    button.disabled = false;
    if (result.error) { say(s[result.error] || s.gone, true); return; }
    if (!result.sent) { say(s.none, true); return; }
    links.value = '';
    say(sentences(result.sent === 1 ? s.sentOne : fill(s.sentMany, { n: result.sent }), result.unread ? plural(result.unread, s.unreadOne, s.unread) : null));
  });
  document.getElementById('file').addEventListener('change', async (event) => {
    const file = event.target.files[0];
    event.target.value = '';
    if (!file) return;
    say(s.importing);
    const result = await post('/file', await file.text());
    if (result.error) { say(s[result.error] || s.badFile, true); return; }
    say(sentences(plural(result.added, s.importedOne, s.imported), result.skipped ? plural(result.skipped, s.skippedOne, s.skipped) : null));
  });
</script>
</body>
</html>
`;
}

module.exports = { address, page, STRINGS };
