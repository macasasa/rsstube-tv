'use strict';
// A QR code for a short piece of text (the address a phone opens to reach this app).
// Written here because the app has no runtime dependencies; it does only what that
// needs: bytes, the lowest error correction (a screen is a clean thing to scan), and
// versions 1 to 5, the ones whose data is a single block. That is 106 bytes at most.
//
// `encode(text)` gives the code as rows of booleans, true for a dark module, without
// the quiet margin around it (four modules, the reader needs it: the drawer adds it).

// Data codewords and error-correction codewords per version, level L.
const VERSIONS = [null, [19, 7], [34, 10], [55, 15], [80, 20], [108, 26]];
const LEVEL_L = 1;

// ---- Reed-Solomon over GF(256), the field QR uses (x^8 + x^4 + x^3 + x^2 + 1).
const EXP = new Array(510);
const LOG = new Array(256);
for (let i = 0, value = 1; i < 255; i++) {
  EXP[i] = EXP[i + 255] = value;
  LOG[value] = i;
  value = (value << 1) ^ (value & 0x80 ? 0x11d : 0);
}
const multiply = (a, b) => (a && b ? EXP[LOG[a] + LOG[b]] : 0);

// The remainder of data · x^count divided by (x - 2^0)(x - 2^1)…(x - 2^(count-1)).
function correction(data, count) {
  let generator = [1];
  for (let i = 0; i < count; i++) {
    const next = new Array(generator.length + 1).fill(0);
    generator.forEach((coefficient, index) => {
      next[index] ^= coefficient;
      next[index + 1] ^= multiply(coefficient, EXP[i]);
    });
    generator = next;
  }
  const remainder = new Array(count).fill(0);
  for (const byte of data) {
    const factor = byte ^ remainder.shift();
    remainder.push(0);
    for (let i = 0; i < count; i++) remainder[i] ^= multiply(generator[i + 1], factor);
  }
  return remainder;
}

// ---- The text as codewords: "bytes" mode, the length, the bytes, then padding.
function codewords(bytes, capacity) {
  const bits = [];
  const push = (value, length) => { for (let i = length - 1; i >= 0; i--) bits.push((value >>> i) & 1); };
  push(0b0100, 4);
  push(bytes.length, 8);
  for (const byte of bytes) push(byte, 8);
  push(0, Math.min(4, capacity * 8 - bits.length));
  while (bits.length % 8) bits.push(0);
  const result = [];
  for (let i = 0; i < bits.length; i += 8) result.push(parseInt(bits.slice(i, i + 8).join(''), 2));
  for (let pad = 0xec; result.length < capacity; pad ^= 0xec ^ 0x11) result.push(pad);
  return result;
}

// ---- The fixed parts every reader looks for. Returns the grid with them drawn and
// `fixed`, which marks the modules that data may not use.
function frame(version) {
  const size = 17 + 4 * version;
  const modules = Array.from({ length: size }, () => new Array(size).fill(false));
  const fixed = Array.from({ length: size }, () => new Array(size).fill(false));
  const set = (x, y, dark) => {
    if (x < 0 || y < 0 || x >= size || y >= size) return;
    modules[y][x] = dark;
    fixed[y][x] = true;
  };
  // Timing: the dotted lines that give the reader its grid.
  for (let i = 0; i < size; i++) { set(6, i, i % 2 === 0); set(i, 6, i % 2 === 0); }
  // The three corner squares, each with a light border.
  for (const [cx, cy] of [[3, 3], [size - 4, 3], [3, size - 4]]) {
    for (let dy = -4; dy <= 4; dy++) {
      for (let dx = -4; dx <= 4; dx++) {
        const ring = Math.max(Math.abs(dx), Math.abs(dy));
        set(cx + dx, cy + dy, ring !== 2 && ring !== 4);
      }
    }
  }
  // The small square near the fourth corner (versions 2 and up).
  if (version > 1) {
    for (let dy = -2; dy <= 2; dy++) {
      for (let dx = -2; dx <= 2; dx++) set(size - 7 + dx, size - 7 + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
    }
  }
  // Room for the format bits, written once the mask is chosen.
  for (let i = 0; i < 9; i++) { set(8, i, modules[i][8]); set(i, 8, modules[8][i]); }
  for (let i = 0; i < 8; i++) { set(size - 1 - i, 8, false); set(8, size - 1 - i, false); }
  set(8, size - 8, true);
  return { size, modules, fixed };
}

// The level and the mask, protected by their own code, in two places.
function writeFormat(modules, size, mask) {
  const data = (LEVEL_L << 3) | mask;
  let remainder = data;
  for (let i = 0; i < 10; i++) remainder = (remainder << 1) ^ ((remainder >>> 9) * 0x537);
  const bits = ((data << 10) | remainder) ^ 0x5412;
  const bit = (i) => ((bits >>> i) & 1) === 1;
  for (let i = 0; i <= 5; i++) modules[i][8] = bit(i);
  modules[7][8] = bit(6);
  modules[8][8] = bit(7);
  modules[8][7] = bit(8);
  for (let i = 9; i < 15; i++) modules[8][14 - i] = bit(i);
  for (let i = 0; i < 8; i++) modules[8][size - 1 - i] = bit(i);
  for (let i = 8; i < 15; i++) modules[size - 15 + i][8] = bit(i);
}

// The eight patterns a code can be flipped with, so it never looks like its own
// fixed parts or goes all one colour.
const MASKS = [
  (x, y) => (x + y) % 2 === 0,
  (x, y) => y % 2 === 0,
  (x) => x % 3 === 0,
  (x, y) => (x + y) % 3 === 0,
  (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0,
  (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0,
  (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0
];

// How hard a grid is to read, by the standard's four measures: long runs of one
// colour, 2×2 blocks, shapes like a corner square, and an uneven share of dark.
function penalty(modules, size) {
  let total = 0;
  const lines = [];
  for (let i = 0; i < size; i++) {
    lines.push(modules[i]);
    lines.push(modules.map((row) => row[i]));
  }
  for (const line of lines) {
    let run = 1;
    for (let i = 1; i <= size; i++) {
      if (i < size && line[i] === line[i - 1]) { run++; continue; }
      if (run >= 5) total += run - 2;
      run = 1;
    }
    const text = line.map((dark) => (dark ? '1' : '0')).join('');
    for (const shape of ['10111010000', '00001011101']) {
      for (let at = text.indexOf(shape); at >= 0; at = text.indexOf(shape, at + 1)) total += 40;
    }
  }
  let dark = 0;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      if (modules[y][x]) dark++;
      if (x + 1 < size && y + 1 < size && modules[y][x] === modules[y][x + 1]
        && modules[y][x] === modules[y + 1][x] && modules[y][x] === modules[y + 1][x + 1]) total += 3;
    }
  }
  return total + Math.floor(Math.abs(dark * 20 - size * size * 10) / (size * size)) * 10;
}

function encode(text) {
  const bytes = [...Buffer.from(String(text), 'utf8')];
  const version = VERSIONS.findIndex((entry) => entry && bytes.length <= entry[0] - 2);
  if (version < 0) throw new Error('Too long for a QR code here');
  const [capacity, extra] = VERSIONS[version];
  const data = codewords(bytes, capacity);
  const all = [...data, ...correction(data, extra)];

  const { size, modules, fixed } = frame(version);
  // The bits go in two-module columns from the right edge, snaking up and down,
  // around the fixed parts.
  let index = 0;
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    const upward = ((right + 1) & 2) === 0;
    for (let step = 0; step < size; step++) {
      const y = upward ? size - 1 - step : step;
      for (const x of [right, right - 1]) {
        if (fixed[y][x]) continue;
        modules[y][x] = index < all.length * 8 && ((all[index >>> 3] >>> (7 - (index & 7))) & 1) === 1;
        index++;
      }
    }
  }

  let best = null;
  for (let mask = 0; mask < MASKS.length; mask++) {
    const candidate = modules.map((row, y) => row.map((dark, x) => (fixed[y][x] ? dark : dark !== MASKS[mask](x, y))));
    writeFormat(candidate, size, mask);
    const score = penalty(candidate, size);
    if (!best || score < best.score) best = { score, modules: candidate };
  }
  return best.modules;
}

module.exports = { encode };
