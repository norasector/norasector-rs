//! P25 forward error correction. BCH and the shortened Reed-Solomon
//! codes use the same field GF(64), with primitive polynomial x^6+x+1.
use super::vocoder::Ambe;
use std::sync::LazyLock;

struct Field {
    exp: [u8; 126],
    log: [usize; 64],
}
static GF: LazyLock<Field> = LazyLock::new(|| {
    let mut f = Field {
        exp: [0; 126],
        log: [0; 64],
    };
    let mut x = 1;
    for i in 0..63 {
        f.exp[i] = x;
        f.exp[i + 63] = x;
        f.log[x as usize] = i;
        x <<= 1;
        if x & 64 != 0 {
            x ^= 0x43;
        }
    }
    f
});
impl Field {
    fn mul(&self, x: u8, y: u8) -> u8 {
        if x == 0 || y == 0 {
            0
        } else {
            self.exp[self.log[x as usize] + self.log[y as usize]]
        }
    }
    fn inv(&self, x: u8) -> u8 {
        self.exp[63 - self.log[x as usize]]
    }
    fn eval(&self, coeffs: &[u8], x: u8) -> u8 {
        coeffs.iter().fold(0, |y, &c| self.mul(y, x) ^ c)
    }
}

// Berlekamp-Massey followed by a Chien search. Positions are powers
// of alpha, so zero corresponds to the last transmitted symbol.
fn locate(s: &[u8]) -> Option<Vec<usize>> {
    let f = &*GF;
    let (mut c, mut b) = ([0; 29], [0; 29]);
    c[0] = 1;
    b[0] = 1;
    let (mut degree, mut shift, mut last) = (0, 1, 1);
    for i in 0..s.len() {
        let mut d = s[i];
        for j in 1..=degree {
            d ^= f.mul(c[j], s[i - j]);
        }
        if d != 0 {
            let old = c;
            let scale = f.mul(d, f.inv(last));
            for j in shift..=s.len() {
                c[j] ^= f.mul(scale, b[j - shift]);
            }
            if 2 * degree <= i {
                degree = i + 1 - degree;
                b = old;
                last = d;
                shift = 0;
            }
        }
        shift += 1;
    }
    if 2 * degree > s.len() {
        return None;
    }
    let positions: Vec<_> = (0..63)
        .filter(|&p| f.eval(&c[..=degree], f.exp[p]) == 0)
        .collect();
    (positions.len() == degree).then_some(positions)
}

pub fn correct(data: &mut [u8], parity: usize, missing: &[usize]) -> bool {
    let n = data.len();
    if missing.len() > parity {
        return false;
    }
    let f = &*GF;
    let mut synd = [0; 28];
    for (i, s) in synd[..parity].iter_mut().enumerate() {
        *s = f.eval(data, f.exp[i + 1]);
    }
    if synd[..parity].iter().all(|&x| x == 0) {
        return true;
    }
    let mut reduced = synd;
    let mut size = parity;
    for &idx in missing {
        size -= 1;
        for i in 0..size {
            reduced[i] = reduced[i + 1] ^ f.mul(reduced[i], f.exp[n - 1 - idx]);
        }
    }
    let Some(mut positions) = locate(&reduced[..size]) else {
        return false;
    };
    positions.extend(missing.iter().map(|&i| n - 1 - i));
    let l = positions.len();
    if l == 0 || positions.iter().any(|&p| p >= n) {
        return false;
    }
    // Solve the Vandermonde system for error magnitudes, then verify.
    let mut a = [[0; 29]; 28];
    for i in 0..l {
        for (j, &p) in positions.iter().enumerate() {
            a[i][j] = f.exp[((i + 1) * p) % 63];
        }
        a[i][l] = synd[i];
    }
    for i in 0..l {
        if a[i][i] == 0 {
            return false;
        }
        let inv = f.inv(a[i][i]);
        for v in &mut a[i][i..=l] {
            *v = f.mul(*v, inv);
        }
        let pivot = a[i];
        for (r, row) in a[..l].iter_mut().enumerate() {
            if r == i {
                continue;
            }
            let m = row[i];
            for j in i..=l {
                row[j] ^= f.mul(m, pivot[j]);
            }
        }
    }
    for (i, &p) in positions.iter().enumerate() {
        data[n - 1 - p] ^= a[i][l];
    }
    (1..=parity).all(|i| f.eval(data, f.exp[i]) == 0)
}

#[cfg(feature = "m1")]
pub use super::m1::{nid, tsbk};

#[cfg(not(feature = "m1"))]
pub fn nid(dibits: &[u8]) -> Option<(u16, u8)> {
    let raw = dibits.iter().fold(0u64, |a, &d| a << 2 | d as u64);
    if raw >> 1 == 0 {
        return None;
    }
    let mut bits: [u8; 63] = std::array::from_fn(|i| ((raw >> (63 - i)) & 1) as u8);
    let old = bits;
    if !correct(&mut bits, 22, &[])
        || bits.iter().any(|&x| x > 1)
        || bits.iter().zip(old).filter(|(x, y)| **x != *y).count() > 4
    {
        return None;
    }
    let data = bits[..16].iter().fold(0u16, |a, &b| a << 1 | b as u16);
    let duid = (data & 15) as u8;
    ((raw & 1 != 0) == matches!(duid, 5 | 10)).then_some((data >> 4, duid))
}

#[cfg(not(feature = "m1"))]
pub fn tsbk(input: &[u8]) -> Option<[u8; 12]> {
    const TABLE: [[u8; 4]; 4] = [[2, 12, 1, 15], [14, 0, 13, 3], [9, 7, 10, 4], [5, 11, 6, 8]];
    let mut path = [[0; 4]; 49];
    let mut metric = [0, 999, 999, 999];
    for (i, row) in path.iter_mut().enumerate() {
        let j = 2 * (i / 4 + [0, 13, 25, 37][i % 4]);
        let word = input[j] << 2 | input[j + 1];
        let mut next = [999; 4];
        for state in 0..4 {
            for prev in 0..4 {
                let cost = metric[prev] + (word ^ TABLE[prev][state]).count_ones();
                if cost < next[state] {
                    next[state] = cost;
                    row[state] = prev;
                }
            }
        }
        metric = next;
    }
    if metric[0] >= 40 {
        return None;
    }
    let mut state = path[48][0];
    let mut out = [0; 12];
    for i in (0..48).rev() {
        out[i / 4] |= (state as u8) << (6 - 2 * (i % 4));
        state = path[i][state];
    }
    let mut crc = 0u16;
    for &v in &out[..10] {
        crc ^= (v as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    (!crc == u16::from_be_bytes([out[10], out[11]])).then_some(out)
}

fn syndrome(mut x: u32) -> usize {
    for i in (11..23).rev() {
        if x & (1 << i) != 0 {
            x ^= 0xc75 << (i - 11);
        }
    }
    x as usize
}
static GOLAY: LazyLock<[u32; 2048]> = LazyLock::new(|| {
    let mut lut = [0; 2048];
    for i in 0..23 {
        for j in 0..=i {
            for k in 0..=j {
                let mask = 1 << i | 1 << j | 1 << k;
                lut[syndrome(mask)] = mask;
            }
        }
    }
    lut
});
fn golay(x: u32) -> (u32, u32) {
    let mask = GOLAY[syndrome(x)];
    ((x ^ mask) >> 11, mask.count_ones())
}
fn hamming(mut x: u32, cols: &[u32]) -> u32 {
    let mut s = 0;
    for (i, &c) in cols.iter().rev().enumerate() {
        if x & (1 << i) != 0 {
            s ^= c;
        }
    }
    if let Some(i) = cols.iter().rev().position(|&c| c == s) {
        x ^= 1 << i;
    }
    x >> 4
}
fn pn(seed: &mut u32, n: usize) -> u32 {
    let mut mask = 0;
    for _ in 0..n {
        *seed = (173 * *seed + 13849) & 65535;
        mask = mask << 1 | *seed >> 15;
    }
    mask
}
fn bit(input: &[u8], k: usize) -> u32 {
    ((input[k / 2] >> (1 - k % 2)) & 1) as u32
}

pub fn imbe(d: &[u8]) -> Option<[u8; 88]> {
    let mut bits = [0; 88];
    let mut pos = 0;
    let mut i = 0;
    let mut seed = 0;
    let mut errors = 0;
    for (row, n) in [23, 23, 23, 23, 15, 15, 15, 7].into_iter().enumerate() {
        let mut x = 0;
        for _ in 0..n {
            let k = 6 * (i % 24) + ((i / 24) ^ (i & 1));
            x = x << 1 | bit(d, k);
            i += 1;
        }
        if (1..=6).contains(&row) {
            x ^= pn(&mut seed, n);
        }
        let (v, width) = match n {
            23 => {
                let (v, e) = golay(x);
                errors += e;
                if row == 0 {
                    if e >= 2 {
                        return None;
                    }
                    seed = v << 4;
                }
                (v, 12)
            }
            15 => (
                hamming(x, &[15, 14, 13, 12, 11, 10, 9, 7, 6, 5, 3, 8, 4, 2, 1]),
                11,
            ),
            _ => (x, 7),
        };
        for j in (0..width).rev() {
            bits[pos] = ((v >> j) & 1) as u8;
            pos += 1;
        }
    }
    (errors < 10).then_some(bits)
}

pub fn clear_voice(duid: u8, data: &[u8]) -> Option<(u32, u32, bool)> {
    if data.len() != 784 {
        return None;
    }
    let mut s: [u8; 24] = std::array::from_fn(|i| {
        let off = 144 + 92 * (i / 4) + 5 * (i % 4);
        let x = data[off..off + 5].iter().fold(0, |a, &d| a << 2 | d as u32);
        hamming(x, &[14, 13, 11, 7, 3, 12, 8, 4, 2, 1]) as u8
    });
    if duid == 10 {
        return (correct(&mut s, 8, &[]) && (s[12] << 2 | s[13] >> 4) == 0x80)
            .then_some((0, 0, false));
    }
    if !correct(&mut s, 12, &[]) || s[0] != 0 || s[1] >> 4 != 0 || s[2] & 1 != 0 {
        return None;
    }
    let group = ((s[5] as u32 & 15) << 12) | ((s[6] as u32) << 6) | s[7] as u32;
    let src = s[8..12].iter().fold(0, |a, &x| a << 6 | x as u32);
    // The first two service-option bits are emergency and protected voice.
    (group != 0).then_some((group, src, s[2] & 2 != 0))
}

// OP25 p25p2_vf.cc. Extended Golay adds even parity to row zero.
pub fn ambe(input: &[u8]) -> Option<Ambe> {
    const ROWS: [&[usize]; 4] = [
        &[
            21, 17, 13, 9, 5, 1, 68, 64, 60, 56, 52, 48, 44, 40, 36, 32, 28, 24, 20, 16, 12, 8, 4,
            0,
        ],
        &[
            42, 38, 34, 30, 26, 22, 18, 14, 10, 6, 2, 69, 65, 61, 57, 53, 49, 45, 41, 37, 33, 29,
            25,
        ],
        &[15, 11, 7, 3, 70, 66, 62, 58, 54, 50, 46],
        &[71, 67, 63, 59, 55, 51, 47, 43, 39, 35, 31, 27, 23, 19],
    ];
    let [word, y, c, d] = ROWS.map(|row| row.iter().rev().fold(0, |v, &k| v << 1 | bit(input, k)));
    let (a, e) = golay(word >> 1);
    let e0 = e + ((word.count_ones() + e) & 1);
    let (b, e1) = golay(y ^ pn(&mut (a << 4), 23));
    if e0 > 3 || e0 + e1 >= 6 {
        return None;
    }
    if a >> 6 == 63 && d & 15 == 0 {
        let ids = [
            b >> 4,
            (b & 15) << 4 | c >> 7,
            (c & 127) << 1 | d >> 13,
            (d >> 5) & 255,
        ];
        for &id in &ids[..2] {
            if ids.iter().filter(|&&v| v == id).count() >= 3 && matches!(id,5..=122|128..=163|255) {
                return Some(Ambe::Tone(
                    id as usize,
                    ((a & 63) << 1 | (d >> 4) & 1) as usize,
                ));
            }
        }
        return None;
    }
    let p = [
        (a >> 5) & 0x78 | (d >> 9) & 7,
        (a >> 3) & 30 | (d >> 13) & 1,
        (a << 1) & 30 | (d >> 12) & 1,
        (b >> 3) & 0x1fe | (d >> 8) & 1,
        (b << 3) & 0x78 | (d >> 5) & 7,
        (c >> 6) & 30 | (d >> 4) & 1,
        (c >> 3) & 14 | (d >> 3) & 1,
        c & 14 | (d >> 2) & 1,
        (c << 2) & 4 | d & 3,
    ]
    .map(|v| v as usize);
    matches!(p[0], 0..=119 | 124 | 125).then_some(Ambe::Speech(p))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn voice_codeword() {
        let cw = b"003223130330122330112103101120310223".map(|d| d - b'0');
        for i in 0..36 {
            let mut data = cw;
            let bit = i / 2 * 4 + i % 2;
            data[bit / 2] ^= 2 >> (bit % 2);
            assert!(matches!(
                ambe(&data),
                Some(Ambe::Speech([50, 11, 20, 233, 62, 17, 6, 3, 5]))
            ));
        }
    }
    #[test]
    fn erasures_and_errors() {
        let mut data = [0; 44];
        let lost = [0, 1, 2, 3, 12, 13, 14, 15];
        for i in lost {
            data[i] = 12;
        }
        for i in 0..10 {
            data[20 + i] = i as u8 + 1;
        }
        assert!(correct(&mut data, 28, &lost));
        assert_eq!(data, [0; 44]);
    }
}
