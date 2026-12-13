'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const http = require('http');

const qr = require('../core/qr');
const links = require('../core/links');
const phone = require('../core/phone');
const { PhoneDoor } = require('../app/phone');

// Reads a code back the way a scanner does, sharing nothing with the encoder: the
// format bits give the mask, the modules are walked in the standard's order, the
// error-correction is checked, and the text comes out of the data.
function decode(modules) {
  const size = modules.length;
  const version = (size - 17) / 4;
  const [dataCount, extra] = [null, [19, 7], [34, 10], [55, 15], [80, 20], [108, 26]][version];
  const fixed = (x, y) => (x < 9 && y < 9) || (x >= size - 8 && y < 9) || (x < 9 && y >= size - 8) || x === 6 || y === 6
    || (version > 1 && x >= size - 9 && x <= size - 5 && y >= size - 9 && y <= size - 5);

  let format = 0;
  const places = [[8, 0], [8, 1], [8, 2], [8, 3], [8, 4], [8, 5], [8, 7], [8, 8], [7, 8], [5, 8], [4, 8], [3, 8], [2, 8], [1, 8], [0, 8]];
  places.forEach(([x, y], bit) => { if (modules[y][x]) format |= 1 << bit; });
  format ^= 0x5412;
  // A valid format word leaves no remainder when divided by its generator.
  let remainder = format;
  for (let bit = 14; bit >= 10; bit--) if (remainder & (1 << bit)) remainder ^= 0x537 << (bit - 10);
  assert.equal(remainder, 0, 'format bits');
  assert.equal(format >>> 13, 1, 'level L');
  const mask = [
    (x, y) => (x + y) % 2 === 0, (x, y) => y % 2 === 0, (x) => x % 3 === 0, (x, y) => (x + y) % 3 === 0,
    (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0, (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
    (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0, (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0
  ][(format >>> 10) & 7];

  const bits = [];
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    const upward = ((right + 1) & 2) === 0;
    for (let step = 0; step < size; step++) {
      const y = upward ? size - 1 - step : step;
      for (const x of [right, right - 1]) if (!fixed(x, y)) bits.push(modules[y][x] !== mask(x, y) ? 1 : 0);
    }
  }
  const bytes = [];
  for (let i = 0; i < (dataCount + extra) * 8; i += 8) bytes.push(parseInt(bits.slice(i, i + 8).join(''), 2));

  // The whole word, read as a polynomial, is zero at each of the generator's roots.
  const times = (a, b) => { let result = 0; for (; b; b >>= 1, a = (a << 1) ^ (a & 0x80 ? 0x11d : 0)) if (b & 1) result ^= a; return result; };
  for (let root = 0, power = 1; root < extra; root++, power = times(power, 2)) {
    assert.equal(bytes.reduce((sum, byte) => times(sum, power) ^ byte, 0), 0, `error correction, root ${root}`);
  }
  const data = bytes.slice(0, dataCount).map((byte) => byte.toString(2).padStart(8, '0')).join('');
  assert.equal(data.slice(0, 4), '0100', 'byte mode');
  const length = parseInt(data.slice(4, 12), 2);
  return Buffer.from(Array.from({ length }, (unused, i) => parseInt(data.slice(12 + i * 8, 20 + i * 8), 2))).toString('utf8');
}

test('QR code: reads back as the text, at every size', () => {
  const address = 'http://192.168.1.23:49152/x7Kq9aZp3Lw';
  const code = qr.encode(address);
  assert.equal(code.length, 29);
  assert.ok(code.every((row) => row.length === 29 && row.every((module) => typeof module === 'boolean')));
  assert.equal(decode(code), address);
  // The three corner squares and the dark module every code has.
  for (const [x, y] of [[0, 0], [22, 0], [0, 22]]) {
    assert.deepEqual(code.slice(y, y + 7).map((row) => row.slice(x, x + 7).map(Number).join('')),
      ['1111111', '1000001', '1011101', '1011101', '1011101', '1000001', '1111111']);
  }
  assert.equal(code[21][8], true);
  for (const [length, size] of [[1, 21], [17, 21], [18, 25], [32, 25], [53, 29], [78, 33], [79, 37], [106, 37]]) {
    const sized = qr.encode('a'.repeat(length));
    assert.equal(sized.length, size, `${length} bytes`);
    assert.equal(decode(sized), 'a'.repeat(length));
  }
  assert.equal(decode(qr.encode('päivää 日本')), 'päivää 日本');
  assert.throws(() => qr.encode('a'.repeat(107)));
});

test('links in what a phone sends: every one, once, and the lines without', () => {
  const text = ['https://youtu.be/CpD0CIuIlR8', '@veritasium', 'hello there', '',
    'Look https://youtu.be/CpD0CIuIlR8 and (https://www.youtube.com/@mkbhd), ok', '  https://youtu.be/CpD0CIuIlR8  '].join('\r\n');
  assert.deepEqual(links.findLinks(text), {
    links: ['https://youtu.be/CpD0CIuIlR8', '@veritasium', 'https://www.youtube.com/@mkbhd'], unread: 1
  });
  // A bare word counts only alone on its line, as in the Add field.
  assert.deepEqual(links.findLinks('watch @veritasium tonight'), { links: [], unread: 1 });
  assert.deepEqual(links.findLinks(''), { links: [], unread: 0 });
  assert.deepEqual(links.findLinks(null), { links: [], unread: 0 });
  const many = Array.from({ length: 80 }, (unused, i) => `https://www.youtube.com/@channel${i}`).join('\n');
  assert.equal(links.findLinks(many).links.length, 50);
});

test('the address a phone can reach', () => {
  const v4 = (address, internal = false) => ({ family: 'IPv4', address, internal });
  assert.equal(phone.address({ lo: [v4('127.0.0.1', true)], wlan0: [{ family: 'IPv6', address: 'fe80::1', internal: false }, v4('192.168.1.23')] }), '192.168.1.23');
  // The home network before a container's or a VPN's, whatever order they come in.
  assert.equal(phone.address({ docker0: [v4('172.17.0.1')], tailscale0: [v4('100.80.1.2')], enp3s0: [v4('10.0.0.7')] }), '10.0.0.7');
  assert.equal(phone.address({ docker0: [v4('192.168.49.1')], wlan0: [v4('192.168.1.23')] }), '192.168.1.23');
  assert.equal(phone.address({ eth0: [v4('8.8.4.4')], wlan0: [v4('192.168.1.23')] }), '192.168.1.23');
  // Older Node gave the family as a number.
  assert.equal(phone.address({ wlan0: [{ family: 4, address: '192.168.1.23', internal: false }] }), '192.168.1.23');
  // No router answered, or no network at all.
  assert.equal(phone.address({ lo: [v4('127.0.0.1', true)], wlan0: [v4('169.254.10.2')] }), null);
  assert.equal(phone.address({}), null);
  assert.equal(phone.address(null), null);
});

test('the phone\'s page: translated, and nothing in a string can break out of it', () => {
  const html = phone.page({ title: 'Lisää <RSSTubeen>', send: '</script><script>alert(1)</script>' }, 'NONCE');
  assert.ok(html.includes('<h1>Lisää &#60;RSSTubeen&#62;</h1>'));
  assert.equal(html.split('</script>').length, 2, 'one script, ended once');
  assert.ok(!html.includes('<script>alert'));
  assert.ok(html.includes(phone.STRINGS.intro.replace(/'/g, '&#39;')));
  assert.ok(!html.includes('—'));
});

test('the phone\'s page says which language it speaks, and counts in it', () => {
  const html = phone.page({ language: 'fr', importedOne: '{n} chaîne ajoutée.' }, 'NONCE');
  assert.ok(html.startsWith('<!doctype html>\n<html lang="fr">'));
  assert.ok(html.includes('"language":"fr"') && html.includes('new Intl.PluralRules(s.language)'));
  assert.ok(html.includes('{n} chaîne ajoutée.'));
  // Anything but a language's code is English, and never part of the page.
  const odd = phone.page({ language: '"><script>alert(1)</script>' }, 'NONCE');
  assert.ok(odd.includes('<html lang="en">') && !odd.includes('<script>alert'));
});

// A door on this machine's own address, with a network that has only that.
async function door(overrides = {}) {
  const got = { links: [], files: [] };
  const opened = new PhoneDoor({
    onLinks: (found) => got.links.push(found),
    onFile: async (xml) => { got.files.push(xml); return xml.includes('<opml') ? { added: 3, skipped: 1, total: 4 } : { error: 'malformed' }; },
    interfaces: () => ({ wlan0: [{ family: 'IPv4', address: '127.0.0.1', internal: false }] }),
    ...overrides
  });
  return { opened, got, ...(await opened.open()) };
}

test('phone door: the page, links and a channel file, for whoever has the key', async () => {
  const { opened, got, url } = await door({ strings: { send: 'Lähetä' } });
  try {
    assert.match(url, /^http:\/\/127\.0\.0\.1:\d+\/[A-Za-z0-9_-]{11}$/);
    const page = await fetch(url);
    assert.equal(page.status, 200);
    assert.match(page.headers.get('content-type'), /^text\/html/);
    assert.equal(page.headers.get('cache-control'), 'no-store');
    const policy = page.headers.get('content-security-policy');
    assert.match(policy, /default-src 'none'/);
    const html = await page.text();
    assert.ok(html.includes('Lähetä') && html.includes(policy.match(/nonce-([^']+)/)[1]));

    const post = (path, body) => fetch(url + path, { method: 'POST', body });
    assert.deepEqual(await (await post('/links', 'https://youtu.be/CpD0CIuIlR8\nfoo\n@veritasium')).json(), { sent: 2, unread: 1 });
    assert.deepEqual(got.links, [['https://youtu.be/CpD0CIuIlR8', '@veritasium']]);
    assert.deepEqual(await (await post('/links', 'nothing')).json(), { sent: 0, unread: 1 });
    assert.equal(got.links.length, 1);

    assert.deepEqual(await (await post('/file', '<opml version="2.0"/>')).json(), { added: 3, skipped: 1 });
    assert.deepEqual(await (await post('/file', 'hello')).json(), { error: 'badFile' });
    assert.equal((await post('/links', 'x'.repeat(300_001))).status, 413);
    assert.equal(got.links.length, 1);
  } finally {
    opened.close();
  }
});

test('phone door: nothing for anyone else, and nothing once closed', async () => {
  const { opened, got, url } = await door();
  const { origin, pathname } = new URL(url);
  try {
    for (const path of ['/', '/favicon.ico', pathname.slice(0, -1), pathname + 'x', pathname + '/links/more', '/' + 'A'.repeat(11) + '/links']) {
      const response = await fetch(origin + path, { method: path.includes('links') ? 'POST' : 'GET', body: path.includes('links') ? '@veritasium' : undefined });
      assert.equal(response.status, 404, path);
      assert.equal(await response.text(), '');
    }
    assert.equal((await fetch(url + '/links')).status, 404);
    assert.equal((await fetch(url, { method: 'DELETE' })).status, 404);
    // Reached under another name (a web page that pointed its own name here): refused.
    const status = await new Promise((resolve, reject) => {
      http.get(url, { headers: { Host: 'elsewhere.example' } }, (response) => { response.resume(); resolve(response.statusCode); }).on('error', reject);
    });
    assert.equal(status, 404);
    assert.equal(got.links.length, 0);

    // Opening again is a new key and a new port; the old address is dead.
    const again = await opened.open();
    assert.notEqual(again.url, url);
    await assert.rejects(fetch(url));
    assert.equal((await fetch(again.url)).status, 200);
    opened.close();
    await assert.rejects(fetch(again.url));
  } finally {
    opened.close();
  }
});

test('phone door: no network, no door', async () => {
  const { error, url } = await door({ interfaces: () => ({ lo: [{ family: 'IPv4', address: '127.0.0.1', internal: true }] }) });
  assert.equal(error, 'network');
  assert.equal(url, undefined);
});
