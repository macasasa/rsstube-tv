'use strict';
// What the app decides about its own updates, with nothing but its inputs: which
// version is newer, what a release from GitHub says, and whether a release's files
// are the ones the project signed.
//
// Every release's SHA256SUMS is signed (scripts/sign-release.js) with a key that
// only GitHub's release workflow holds. The app carries the public half below and
// takes nothing it can't check against it: a download that is damaged, or made by
// anyone who isn't the release workflow, is never installed, whoever served it.

const crypto = require('crypto');

// The public half of the release signing key (Ed25519, SubjectPublicKeyInfo in
// base64). Changing it means every app installed before can't take an update.
// Public on purpose: it only checks signatures. The secret scanner can't tell it
// from a key, so this one line is marked for it.
const RELEASE_KEY = 'MCowBQYDK2VwAyEAEe6oumZBgQoFP/KncL+DyiA/37flwXCnKodfiSvC1k8='; // gitleaks:allow

// The only place releases come from.
const REPOSITORY = 'macasasa/rsstube-tv';
const NEWEST_RELEASE = `https://api.github.com/repos/${REPOSITORY}/releases/latest`;
const DOWNLOADS = `https://github.com/${REPOSITORY}/releases/download/`;

// Release notes are a few lines; a page of them is cut here.
const LONGEST_NOTES = 4000;

// "0.3.0" or "v0.3.0" as numbers; anything else (a name, "0.3.0-beta") is not a
// version that is compared.
function numbers(version) {
  const match = /^v?(\d{1,9})\.(\d{1,9})\.(\d{1,9})$/.exec(String(version || ''));
  return match ? match.slice(1).map(Number) : null;
}

function isNewer(candidate, running) {
  const [a, b] = [numbers(candidate), numbers(running)];
  if (!a || !b) return false;
  for (let index = 0; index < 3; index += 1) if (a[index] !== b[index]) return a[index] > b[index];
  return false;
}

// A release's text as a person reads it: without the line the release workflow
// signs every draft with, and no longer than a screen or two.
function notes(body) {
  const text = String(body || '').split(/\r?\n/).map((line) => line.trimEnd())
    .filter((line) => !line.trimStart().startsWith('Built by the Release workflow')).join('\n').trim();
  const letters = [...text];
  return letters.length <= LONGEST_NOTES ? text : letters.slice(0, LONGEST_NOTES).join('').trimEnd() + '…';
}

// The files of this architecture's app in a release.
const archiveName = (arch) => `RSSTube-linux-${arch}.tar.gz`;

// GitHub's answer for the newest release, as what the app needs: {version, notes,
// files: {archive, sums, signature}}, each an address on this project's own
// releases. Null for anything else: a draft, a pre-release, a release without this
// app or without a signature, a tag that isn't a version.
function readRelease(answer, arch) {
  let release;
  try { release = typeof answer === 'string' ? JSON.parse(answer) : answer; } catch { return null; }
  if (!release || typeof release !== 'object' || release.draft || release.prerelease) return null;
  if (!numbers(release.tag_name)) return null;
  const tag = String(release.tag_name);
  const assets = Array.isArray(release.assets) ? release.assets : [];
  const address = (name) => {
    const asset = assets.find((item) => item && item.name === name);
    // Only ever this project's release of this tag, whatever the answer says.
    const expected = DOWNLOADS + encodeURIComponent(tag) + '/' + encodeURIComponent(name);
    return asset && asset.browser_download_url === expected ? expected : null;
  };
  const files = { archive: address(archiveName(arch)), sums: address('SHA256SUMS'), signature: address('SHA256SUMS.sig') };
  if (!files.archive || !files.sums || !files.signature) return null;
  const archive = assets.find((item) => item.name === archiveName(arch));
  return { version: tag.replace(/^v/, ''), notes: notes(release.body), files, size: Number(archive.size) || 0 };
}

// Whether `signature` (base64) is the release key's signature of `sums` (the bytes
// of SHA256SUMS). `key` is for the tests, which sign with a key of their own.
function signedByRelease(sums, signature, key = RELEASE_KEY) {
  try {
    const publicKey = crypto.createPublicKey({ key: Buffer.from(key, 'base64'), format: 'der', type: 'spki' });
    const bytes = Buffer.from(String(signature).trim(), 'base64');
    return bytes.length === 64 && crypto.verify(null, Buffer.from(sums), publicKey, bytes);
  } catch {
    return false;
  }
}

// The SHA-256 that SHA256SUMS gives for `name`, or null. The file is sha256sum's
// own: "<64 hex>  <name>" a line.
function sumFor(sums, name) {
  for (const line of String(sums).split(/\r?\n/)) {
    const match = /^([0-9a-f]{64}) [ *](.+)$/.exec(line);
    if (match && match[2] === name) return match[1];
  }
  return null;
}

module.exports = { RELEASE_KEY, NEWEST_RELEASE, numbers, isNewer, notes, archiveName, readRelease, signedByRelease, sumFor };
