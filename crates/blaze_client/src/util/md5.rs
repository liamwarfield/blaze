//! Port of `src/main/cpp/util/md5.h` and `md5.cc` (`blaze_util::Md5Digest`, RSA Data
//! Security's MD5 as Bazel's client carries it).
//!
//! The C++ keeps the running state, which `String()` prints at any time (the digest once
//! `Finish()` ran; `Finish()` does not reset it), so the algorithm is ported rather than taken
//! from a crate that hides its state.

// Java: src/main/cpp/util/md5.cc:61 k8Bytes
const K8_BYTES: u32 = 64;
// Java: src/main/cpp/util/md5.cc:62 k8ByteMask
const K8_BYTE_MASK: u32 = 63;

// Java: src/main/cpp/util/md5.cc:64 kPadding
const K_PADDING: [u8; 64] = {
    let mut p = [0u8; 64];
    p[0] = 0x80;
    p
};

// Java: src/main/cpp/util/md5.h:39 Md5Digest
/// Incremental MD5 computation.
#[derive(Clone)]
pub struct Md5Digest {
    /// state (ABCD)
    state: [u32; 4],
    /// number of bytes, modulo 2^64 (lsb first)
    count: [u32; 2],
    /// input buffer
    ctx_buffer: [u8; 128],
    ctx_buffer_len: u32,
}

impl Default for Md5Digest {
    fn default() -> Self {
        Self::new()
    }
}

impl Md5Digest {
    /// The MD5 digest is always 128 bits = 16 bytes.
    pub const K_DIGEST_LENGTH: usize = 16;

    // Java: src/main/cpp/util/md5.cc:96 Md5Digest::Md5Digest
    pub fn new() -> Self {
        let mut digest = Md5Digest {
            state: [0; 4],
            count: [0; 2],
            ctx_buffer: [0; 128],
            ctx_buffer_len: 0,
        };
        digest.reset();
        digest
    }

    // Java: src/main/cpp/util/md5.cc:107 Md5Digest::Reset
    /// Resets the context so that it can be used to calculate another MD5 digest.
    pub fn reset(&mut self) {
        self.count = [0, 0];
        self.ctx_buffer_len = 0;
        // Load magic initialization constants.
        self.state = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    }

    // Java: src/main/cpp/util/md5.cc:117 Md5Digest::Update
    /// Adds `buf` to the MD5 digest.
    ///
    /// PORT: the C++ copies unaligned input into the buffer block by block (`UNALIGNED_P`)
    /// before transforming it; the words read are the same either way.
    pub fn update(&mut self, buf: &[u8]) {
        let mut input = buf;
        let mut length = buf.len() as u32;

        let buffer_space_len = K8_BYTES - self.ctx_buffer_len;

        // Transform as many times as possible.
        if length >= buffer_space_len {
            if buffer_space_len != 0 && self.ctx_buffer_len != 0 {
                // Copy more bytes to fill the complete buffer
                let start = self.ctx_buffer_len as usize;
                self.ctx_buffer[start..start + buffer_space_len as usize]
                    .copy_from_slice(&input[..buffer_space_len as usize]);
                let block = self.ctx_buffer;
                self.transform(&block[..K8_BYTES as usize]);
                input = &input[buffer_space_len as usize..];
                length -= buffer_space_len;
                self.ctx_buffer_len = 0;
            }

            if length >= K8_BYTES {
                let whole = (length & !K8_BYTE_MASK) as usize;
                self.transform(&input[..whole]);
                input = &input[whole..];
                length &= K8_BYTE_MASK;
            }
        }

        // Buffer remaining input
        let start = self.ctx_buffer_len as usize;
        self.ctx_buffer[start..start + length as usize].copy_from_slice(&input[..length as usize]);
        self.ctx_buffer_len += length;
    }

    // Java: src/main/cpp/util/md5.cc:153 Md5Digest::Finish
    /// Retrieves the computed MD5 digest as a 16 byte array. The state keeps the digest (no
    /// reset).
    pub fn finish(&mut self) -> [u8; 16] {
        self.count[0] = self.count[0].wrapping_add(self.ctx_buffer_len);
        if self.count[0] < self.ctx_buffer_len {
            self.count[1] = self.count[1].wrapping_add(1);
        }

        // Put the 64-bit file length in *bits* at the end of the buffer.
        let size: usize = if self.ctx_buffer_len < 56 { 64 } else { 128 };
        let words = [
            self.count[0] << 3,
            (self.count[1] << 3) | (self.count[0] >> 29),
        ];
        self.ctx_buffer[size - 8..size - 4].copy_from_slice(&words[0].to_le_bytes());
        self.ctx_buffer[size - 4..size].copy_from_slice(&words[1].to_le_bytes());

        let len = self.ctx_buffer_len as usize;
        self.ctx_buffer[len..size - 8].copy_from_slice(&K_PADDING[..size - 8 - len]);

        let block = self.ctx_buffer;
        self.transform(&block[..size]);

        let mut digest = [0u8; 16];
        for (i, word) in self.state.iter().enumerate() {
            digest[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        digest
    }

    // Java: src/main/cpp/util/md5.cc:176 Md5Digest::Transform
    fn transform(&mut self, buffer: &[u8]) {
        let len = buffer.len() as u32;
        self.count[0] = self.count[0].wrapping_add(len);
        if self.count[0] < len {
            self.count[1] = self.count[1].wrapping_add(1);
        }

        let [mut a, mut b, mut c, mut d] = self.state;

        // F, G, H and I are basic MD5 functions (the first one as in Colin Plumb's public
        // domain implementation).
        fn f(x: u32, y: u32, z: u32) -> u32 {
            z ^ (x & (y ^ z))
        }
        fn g(x: u32, y: u32, z: u32) -> u32 {
            f(z, x, y)
        }
        fn h(x: u32, y: u32, z: u32) -> u32 {
            x ^ y ^ z
        }
        fn i(x: u32, y: u32, z: u32) -> u32 {
            y ^ (x | !z)
        }
        // FF, GG, HH and II: `a += fn(b, c, d) + x + ac; a = ROTATE_LEFT(a, s); a += b`.
        #[allow(clippy::too_many_arguments)]
        fn step(
            func: fn(u32, u32, u32) -> u32,
            a: &mut u32,
            b: u32,
            c: u32,
            d: u32,
            x: u32,
            s: u32,
            ac: u32,
        ) {
            *a = a
                .wrapping_add(func(b, c, d))
                .wrapping_add(x)
                .wrapping_add(ac);
            *a = a.rotate_left(s);
            *a = a.wrapping_add(b);
        }

        // (per-round shift amounts S11..S44, word indices and constants of md5.cc:179-341)
        const R1: [(usize, u32, u32); 16] = [
            (0, 7, 0xd76aa478),
            (1, 12, 0xe8c7b756),
            (2, 17, 0x242070db),
            (3, 22, 0xc1bdceee),
            (4, 7, 0xf57c0faf),
            (5, 12, 0x4787c62a),
            (6, 17, 0xa8304613),
            (7, 22, 0xfd469501),
            (8, 7, 0x698098d8),
            (9, 12, 0x8b44f7af),
            (10, 17, 0xffff5bb1),
            (11, 22, 0x895cd7be),
            (12, 7, 0x6b901122),
            (13, 12, 0xfd987193),
            (14, 17, 0xa679438e),
            (15, 22, 0x49b40821),
        ];
        const R2: [(usize, u32, u32); 16] = [
            (1, 5, 0xf61e2562),
            (6, 9, 0xc040b340),
            (11, 14, 0x265e5a51),
            (0, 20, 0xe9b6c7aa),
            (5, 5, 0xd62f105d),
            (10, 9, 0x2441453),
            (15, 14, 0xd8a1e681),
            (4, 20, 0xe7d3fbc8),
            (9, 5, 0x21e1cde6),
            (14, 9, 0xc33707d6),
            (3, 14, 0xf4d50d87),
            (8, 20, 0x455a14ed),
            (13, 5, 0xa9e3e905),
            (2, 9, 0xfcefa3f8),
            (7, 14, 0x676f02d9),
            (12, 20, 0x8d2a4c8a),
        ];
        const R3: [(usize, u32, u32); 16] = [
            (5, 4, 0xfffa3942),
            (8, 11, 0x8771f681),
            (11, 16, 0x6d9d6122),
            (14, 23, 0xfde5380c),
            (1, 4, 0xa4beea44),
            (4, 11, 0x4bdecfa9),
            (7, 16, 0xf6bb4b60),
            (10, 23, 0xbebfbc70),
            (13, 4, 0x289b7ec6),
            (0, 11, 0xeaa127fa),
            (3, 16, 0xd4ef3085),
            (6, 23, 0x4881d05),
            (9, 4, 0xd9d4d039),
            (12, 11, 0xe6db99e5),
            (15, 16, 0x1fa27cf8),
            (2, 23, 0xc4ac5665),
        ];
        const R4: [(usize, u32, u32); 16] = [
            (0, 6, 0xf4292244),
            (7, 10, 0x432aff97),
            (14, 15, 0xab9423a7),
            (5, 21, 0xfc93a039),
            (12, 6, 0x655b59c3),
            (3, 10, 0x8f0ccc92),
            (10, 15, 0xffeff47d),
            (1, 21, 0x85845dd1),
            (8, 6, 0x6fa87e4f),
            (15, 10, 0xfe2ce6e0),
            (6, 15, 0xa3014314),
            (13, 21, 0x4e0811a1),
            (4, 6, 0xf7537e82),
            (11, 10, 0xbd3af235),
            (2, 15, 0x2ad7d2bb),
            (9, 21, 0xeb86d391),
        ];

        // `end_word = cur_word + len / sizeof(uint32_t)`: whole 64-byte blocks (callers pass
        // multiples of 64).
        for block in buffer.chunks_exact(64) {
            let mut x = [0u32; 16];
            for (k, word) in block.chunks_exact(4).enumerate() {
                x[k] = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            }
            let (prev_a, prev_b, prev_c, prev_d) = (a, b, c, d);
            for (round, func) in [
                (&R1, f as fn(u32, u32, u32) -> u32),
                (&R2, g),
                (&R3, h),
                (&R4, i),
            ] {
                for (n, &(k, s, ac)) in round.iter().enumerate() {
                    // The registers rotate: (a, b, c, d), (d, a, b, c), (c, d, a, b), (b, c, d, a).
                    match n % 4 {
                        0 => step(func, &mut a, b, c, d, x[k], s, ac),
                        1 => step(func, &mut d, a, b, c, x[k], s, ac),
                        2 => step(func, &mut c, d, a, b, x[k], s, ac),
                        _ => step(func, &mut b, c, d, a, x[k], s, ac),
                    }
                }
            }
            a = a.wrapping_add(prev_a);
            b = b.wrapping_add(prev_b);
            c = c.wrapping_add(prev_c);
            d = d.wrapping_add(prev_d);
        }

        self.state = [a, b, c, d];
    }

    // Java: src/main/cpp/util/md5.cc:342 Md5Digest::String
    /// Produces a hexadecimal string representation of the state (the digest once `finish` ran)
    /// in the form `[0-9a-f]{32}`.
    pub fn string(&self) -> String {
        let mut bytes = [0u8; 16];
        for (i, word) in self.state.iter().enumerate() {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        hex::encode(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::Md5Digest;
    use md5::{Digest, Md5};

    /// Digests equal the md-5 crate's for lengths around the block and padding boundaries, fed
    /// whole and in pieces.
    #[test]
    fn digest_matches_md5_for_all_boundaries() {
        let data: Vec<u8> = (0..300u32).map(|i| (i * 7 + 3) as u8).collect();
        for len in 0..data.len() {
            let expected = Md5::digest(&data[..len]);
            let mut whole = Md5Digest::new();
            whole.update(&data[..len]);
            assert_eq!(whole.finish()[..], expected[..], "len {len}");
            assert_eq!(whole.string(), hex::encode(expected), "len {len}");
            for split in [1, 3, 63, 64, 65] {
                let mut pieces = Md5Digest::new();
                for chunk in data[..len].chunks(split) {
                    pieces.update(chunk);
                }
                assert_eq!(pieces.finish()[..], expected[..], "len {len} split {split}");
            }
        }
    }

    /// `String()` before `Finish()` prints the running state: the initial constants, then the
    /// state after each whole block.
    #[test]
    fn string_before_finish_is_the_state() {
        let mut digest = Md5Digest::new();
        assert_eq!(digest.string(), "0123456789abcdeffedcba9876543210");
        digest.update(&[0u8; 10]);
        // Fewer than 64 bytes: buffered, the state is unchanged.
        assert_eq!(digest.string(), "0123456789abcdeffedcba9876543210");
    }
}
