'use strict';
// Signs a release: writes SHA256SUMS.sig beside SHA256SUMS in <folder>, the
// signature of that file with the release key. Installed apps take an update only
// when this signature checks out against the public key they carry (core/updates.js).
//   RELEASE_SIGNING_KEY=<the private key, PEM> node scripts/sign-release.js <folder>
//
// Only the Release workflow has the key (a GitHub secret). It refuses without one,
// and refuses a key whose public half isn't the one the app carries: a release the
// installed apps would turn away is never made.
const crypto = require('crypto');
const fs = require('fs');
const path = require('path');
const { RELEASE_KEY, signedByRelease } = require('../core/updates');

const folder = process.argv[2];
const pem = process.env.RELEASE_SIGNING_KEY || '';
if (!folder) { console.error('Usage: RELEASE_SIGNING_KEY=<pem> node scripts/sign-release.js <folder>'); process.exit(2); }
if (!pem.trim()) {
  console.error('REFUSED: no signing key. Set the RELEASE_SIGNING_KEY secret (docs/PUBLISHING.md).');
  console.error('Installed apps take no update that isn\'t signed.');
  process.exit(1);
}
let key;
try { key = crypto.createPrivateKey(pem); } catch { console.error('REFUSED: RELEASE_SIGNING_KEY is not a private key in PEM form.'); process.exit(1); }
const publicHalf = crypto.createPublicKey(key).export({ type: 'spki', format: 'der' }).toString('base64');
if (publicHalf !== RELEASE_KEY) {
  console.error('REFUSED: RELEASE_SIGNING_KEY is not the key whose public half the app carries (core/updates.js).');
  process.exit(1);
}
const sums = fs.readFileSync(path.join(folder, 'SHA256SUMS'));
const signature = crypto.sign(null, sums, key).toString('base64');
// Checked as an installed app will check it, before anyone gets it.
if (!signedByRelease(sums, signature)) { console.error('The signature does not check out.'); process.exit(1); }
fs.writeFileSync(path.join(folder, 'SHA256SUMS.sig'), signature + '\n');
console.log('Signed SHA256SUMS with the release key.');
