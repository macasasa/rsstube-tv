'use strict';
// The door a phone on the same network comes in through, open only while the Add
// from Phone screen is up. It serves one page (core/phone.js) and takes two things
// from it: text with links in it, and a channel file.
//
// It is a plain web server on the home network, so it is kept narrow:
// - It listens on the one address in the QR code and a port picked at random.
// - Every path starts with a random key that exists only in that QR code; anything
//   else gets an empty 404. A new key each time the screen opens.
// - The Host header must be that address, so a web page elsewhere can't reach it
//   by pointing its own name at this machine.
// - What arrives is read as a stranger's text: a size limit, links through
//   core/links, the file through the same reader as Import Channels.

const http = require('http');
const crypto = require('crypto');
const os = require('os');
const links = require('../core/links');
const phone = require('../core/phone');

// A shared playlist travels whole inside its link, which core/shared allows 200 KB.
const MAX_TEXT = 300_000;
const MAX_FILE = 5_000_000;

class PhoneDoor {
  // onLinks(links) is told the links a phone sent; onFile(xml) imports a channel
  // file and resolves with what the page should say ({added, skipped} or {error}).
  constructor({ strings = {}, onLinks, onFile, interfaces = os.networkInterfaces }) {
    Object.assign(this, { strings, onLinks, onFile, interfaces, server: null });
  }

  // Resolves with {url}, or {error: 'network'} when there is no network to be on.
  open() {
    this.close();
    const address = phone.address(this.interfaces());
    if (!address) return Promise.resolve({ error: 'network' });
    const key = crypto.randomBytes(8).toString('base64url');
    return new Promise((resolve) => {
      const server = http.createServer((request, response) => {
        this.answer(request, response, key).catch(() => { if (!response.headersSent) response.writeHead(500); response.end(); });
      });
      // A handful of phones at most; nothing here is worth a queue.
      server.maxConnections = 8;
      server.once('error', () => resolve({ error: 'network' }));
      server.listen(0, address, () => {
        this.server = server;
        this.host = `${address}:${server.address().port}`;
        resolve({ url: `http://${this.host}/${key}` });
      });
    });
  }

  close() {
    if (!this.server) return;
    this.server.close();
    // A phone's browser keeps its connection open; closing must not wait for it.
    this.server.closeAllConnections();
    this.server = null;
  }

  async answer(request, response, key) {
    const reply = (status, body = '', type = 'application/json; charset=utf-8', extra = {}) => {
      response.writeHead(status, { 'Content-Type': type, 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff',
        'Referrer-Policy': 'no-referrer', ...extra });
      response.end(typeof body === 'string' ? body : JSON.stringify(body));
    };
    const path = String(request.url || '').split('?')[0].replace(/\/$/, '');
    const [, given = '', action = '', ...rest] = path.split('/');
    const a = Buffer.from(given), b = Buffer.from(key);
    const known = a.length === b.length && crypto.timingSafeEqual(a, b);
    if (request.headers.host !== this.host || !known || rest.length) return reply(404);

    if (request.method === 'GET' && !action) {
      const nonce = crypto.randomBytes(16).toString('base64');
      return reply(200, phone.page(this.strings, nonce), 'text/html; charset=utf-8', {
        'Content-Security-Policy': `default-src 'none'; style-src 'nonce-${nonce}'; script-src 'nonce-${nonce}'; connect-src 'self'; form-action 'none'; base-uri 'none'; frame-ancestors 'none'`
      });
    }
    if (request.method === 'POST' && action === 'links') {
      const text = await read(request, MAX_TEXT);
      if (text === null) return reply(413, { error: 'tooBig' });
      const found = links.findLinks(text);
      if (found.links.length) this.onLinks(found.links);
      return reply(200, { sent: found.links.length, unread: found.unread });
    }
    if (request.method === 'POST' && action === 'file') {
      const xml = await read(request, MAX_FILE);
      if (xml === null) return reply(413, { error: 'tooBig' });
      const result = await this.onFile(xml);
      return reply(200, result.error ? { error: 'badFile' } : { added: result.added, skipped: result.skipped });
    }
    return reply(404);
  }
}

// The request's body as text, or null once it is longer than `limit`.
function read(request, limit) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    request.on('data', (chunk) => {
      size += chunk.length;
      if (size > limit) { resolve(null); request.resume(); chunks.length = 0; return; }
      if (size <= limit) chunks.push(chunk);
    });
    request.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    request.on('error', reject);
  });
}

module.exports = { PhoneDoor };
