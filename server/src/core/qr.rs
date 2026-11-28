//! A QR code for a short piece of text (the address a phone opens to reach this
//! server, or to link a device). It does only what that needs: bytes, the lowest
//! error correction (a screen is a clean thing to scan), and versions 1 to 5, the
//! ones whose data is a single block. That is 106 bytes at most.
//!
//! `encode(text)` gives the code as rows of booleans, true for a dark module, without
//! the quiet margin around it (four modules, the reader needs it: the drawer adds it).

/// Data codewords and error-correction codewords per version, level L.
const VERSIONS: [(usize, usize); 5] = [(19, 7), (34, 10), (55, 15), (80, 20), (108, 26)];
const LEVEL_L: u32 = 1;

type Grid = Vec<Vec<bool>>;

// ---- Reed-Solomon over GF(256), the field QR uses (x^8 + x^4 + x^3 + x^2 + 1).
struct Field { exp: [u8; 510], log: [usize; 256] }

impl Field {
    fn new() -> Self {
        let (mut exp, mut log, mut value) = ([0u8; 510], [0usize; 256], 1u32);
        for i in 0..255 {
            exp[i] = value as u8;
            exp[i + 255] = value as u8;
            log[value as usize] = i;
            value = (value << 1) ^ if value & 0x80 != 0 { 0x11d } else { 0 };
        }
        Field { exp, log }
    }
    fn multiply(&self, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 { 0 } else { self.exp[self.log[a as usize] + self.log[b as usize]] }
    }
    /// The remainder of data · x^count divided by (x - 2^0)(x - 2^1)…(x - 2^(count-1)).
    fn correction(&self, data: &[u8], count: usize) -> Vec<u8> {
        let mut generator = vec![1u8];
        for i in 0..count {
            let mut next = vec![0u8; generator.len() + 1];
            for (index, coefficient) in generator.iter().enumerate() {
                next[index] ^= coefficient;
                next[index + 1] ^= self.multiply(*coefficient, self.exp[i]);
            }
            generator = next;
        }
        let mut remainder = vec![0u8; count];
        for byte in data {
            let factor = byte ^ remainder.remove(0);
            remainder.push(0);
            for i in 0..count { remainder[i] ^= self.multiply(generator[i + 1], factor); }
        }
        remainder
    }
}

/// The text as codewords: "bytes" mode, the length, the bytes, then padding.
fn codewords(bytes: &[u8], capacity: usize) -> Vec<u8> {
    let mut bits: Vec<u8> = Vec::with_capacity(capacity * 8);
    let mut push = |value: u32, length: u32| for i in (0..length).rev() { bits.push(((value >> i) & 1) as u8); };
    push(0b0100, 4);
    push(bytes.len() as u32, 8);
    for byte in bytes { push(*byte as u32, 8); }
    let terminator = (capacity * 8 - bits.len()).min(4);
    bits.extend(std::iter::repeat_n(0, terminator));
    while bits.len() % 8 != 0 { bits.push(0); }
    let mut result: Vec<u8> = bits.chunks(8).map(|chunk| chunk.iter().fold(0, |byte, bit| (byte << 1) | bit)).collect();
    let mut pad = 0xec;
    while result.len() < capacity { result.push(pad); pad ^= 0xec ^ 0x11; }
    result
}

/// The fixed parts every reader looks for: the grid with them drawn, and which
/// modules data may not use.
fn frame(version: usize) -> (usize, Grid, Grid) {
    let size = 17 + 4 * version;
    let mut modules = vec![vec![false; size]; size];
    let mut fixed = vec![vec![false; size]; size];
    let mut set = |modules: &mut Grid, x: i32, y: i32, dark: bool| {
        if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 { return; }
        modules[y as usize][x as usize] = dark;
        fixed[y as usize][x as usize] = true;
    };
    let last = size as i32 - 1;
    // Timing: the dotted lines that give the reader its grid.
    for i in 0..size as i32 { set(&mut modules, 6, i, i % 2 == 0); set(&mut modules, i, 6, i % 2 == 0); }
    // The three corner squares, each with a light border.
    for (cx, cy) in [(3, 3), (last - 3, 3), (3, last - 3)] {
        for dy in -4i32..=4 { for dx in -4i32..=4 {
            let ring = dx.abs().max(dy.abs());
            set(&mut modules, cx + dx, cy + dy, ring != 2 && ring != 4);
        } }
    }
    // The small square near the fourth corner (versions 2 and up).
    if version > 1 {
        for dy in -2i32..=2 { for dx in -2i32..=2 { set(&mut modules, last - 6 + dx, last - 6 + dy, dx.abs().max(dy.abs()) != 1); } }
    }
    // Room for the format bits, written once the mask is chosen.
    for i in 0..9usize {
        let (down, across) = (modules[i][8], modules[8][i]);
        set(&mut modules, 8, i as i32, down);
        set(&mut modules, i as i32, 8, across);
    }
    for i in 0..8 { set(&mut modules, last - i, 8, false); set(&mut modules, 8, last - i, false); }
    set(&mut modules, 8, last - 7, true);
    (size, modules, fixed)
}

/// The level and the mask, protected by their own code, in two places.
fn write_format(modules: &mut Grid, size: usize, mask: u32) {
    let data = (LEVEL_L << 3) | mask;
    let mut remainder = data;
    for _ in 0..10 { remainder = (remainder << 1) ^ ((remainder >> 9) * 0x537); }
    let bits = ((data << 10) | remainder) ^ 0x5412;
    let bit = |i: usize| (bits >> i) & 1 == 1;
    for i in 0..=5 { modules[i][8] = bit(i); }
    modules[7][8] = bit(6);
    modules[8][8] = bit(7);
    modules[8][7] = bit(8);
    for i in 9..15 { modules[8][14 - i] = bit(i); }
    for i in 0..8 { modules[8][size - 1 - i] = bit(i); }
    for i in 8..15 { modules[size - 15 + i][8] = bit(i); }
}

/// The eight patterns a code can be flipped with, so it never looks like its own
/// fixed parts or goes all one colour.
fn masked(mask: u32, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => (x * y) % 2 + (x * y) % 3 == 0,
        6 => ((x * y) % 2 + (x * y) % 3) % 2 == 0,
        _ => ((x + y) % 2 + (x * y) % 3) % 2 == 0,
    }
}

/// How hard a grid is to read, by the standard's four measures: long runs of one
/// colour, 2×2 blocks, shapes like a corner square, and an uneven share of dark.
fn penalty(modules: &Grid, size: usize) -> usize {
    let mut total = 0;
    let mut lines: Vec<Vec<bool>> = Vec::with_capacity(size * 2);
    for i in 0..size {
        lines.push(modules[i].clone());
        lines.push(modules.iter().map(|row| row[i]).collect());
    }
    for line in &lines {
        let mut run = 1;
        for i in 1..=size {
            if i < size && line[i] == line[i - 1] { run += 1; continue; }
            if run >= 5 { total += run - 2; }
            run = 1;
        }
        let text: String = line.iter().map(|dark| if *dark { '1' } else { '0' }).collect();
        for shape in ["10111010000", "00001011101"] {
            let mut from = 0;
            while let Some(at) = text[from..].find(shape) { total += 40; from += at + 1; }
        }
    }
    let mut dark = 0;
    for y in 0..size { for x in 0..size {
        if modules[y][x] { dark += 1; }
        if x + 1 < size && y + 1 < size && modules[y][x] == modules[y][x + 1] && modules[y][x] == modules[y + 1][x] && modules[y][x] == modules[y + 1][x + 1] { total += 3; }
    } }
    let uneven = (dark as i64 * 20 - (size * size) as i64 * 10).unsigned_abs() as usize / (size * size);
    total + uneven * 10
}

/// The code for `text`, or `None` when it is too long for the sizes made here.
pub fn encode(text: &str) -> Option<Grid> {
    let bytes = text.as_bytes();
    let version = 1 + VERSIONS.iter().position(|(capacity, _)| bytes.len() <= capacity - 2)?;
    let (capacity, extra) = VERSIONS[version - 1];
    let mut all = codewords(bytes, capacity);
    let correction = Field::new().correction(&all, extra);
    all.extend(correction);

    let (size, mut modules, fixed) = frame(version);
    // The bits go in two-module columns from the right edge, snaking up and down,
    // around the fixed parts.
    let mut index = 0;
    let mut right = size as i32 - 1;
    while right >= 1 {
        if right == 6 { right = 5; }
        let upward = (right + 1) & 2 == 0;
        for step in 0..size {
            let y = if upward { size - 1 - step } else { step };
            for x in [right as usize, right as usize - 1] {
                if fixed[y][x] { continue; }
                modules[y][x] = index < all.len() * 8 && (all[index >> 3] >> (7 - (index & 7))) & 1 == 1;
                index += 1;
            }
        }
        right -= 2;
    }

    let mut best: Option<(usize, Grid)> = None;
    for mask in 0..8 {
        let mut candidate = modules.clone();
        for y in 0..size { for x in 0..size {
            if !fixed[y][x] { candidate[y][x] = modules[y][x] != masked(mask, x, y); }
        } }
        write_format(&mut candidate, size, mask);
        let score = penalty(&candidate, size);
        // The first of equally good masks, as the other apps choose.
        if best.as_ref().is_none_or(|(lowest, _)| score < *lowest) { best = Some((score, candidate)); }
    }
    best.map(|(_, grid)| grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codes drawn by the JavaScript app, whose own test reads them back with a
    /// decoder and whose check reads them with Chromium's barcode reader: module for
    /// module the same here, at every size and with text beyond ASCII.
    #[test]
    fn the_same_code_as_the_javascript_app_module_for_module() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../tests/fixtures/qr-from-js.json")).unwrap();
        let mut sizes = Vec::new();
        for case in cases.as_array().unwrap() {
            let text = case["text"].as_str().unwrap();
            let rows: Vec<String> = encode(text).unwrap().iter().map(|row| row.iter().map(|dark| if *dark { '1' } else { '0' }).collect()).collect();
            let expected: Vec<&str> = case["rows"].as_array().unwrap().iter().map(|row| row.as_str().unwrap()).collect();
            assert_eq!(rows, expected, "{text}");
            sizes.push(rows.len());
        }
        assert_eq!(sizes, [21, 29, 33, 37, 37]);
        assert_eq!(encode(&"a".repeat(107)), None);
        assert_eq!(encode("").unwrap().len(), 21);
    }
}
