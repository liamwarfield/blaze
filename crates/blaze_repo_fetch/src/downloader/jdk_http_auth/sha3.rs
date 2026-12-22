//! SHA-3 and SHAKE (FIPS 202, August 2015), for the Digest algorithms `SHA3-224`, `SHA3-256`,
//! `SHA3-384`, `SHA3-512`, `SHAKE128-256` and `SHAKE256-512` that the JDK's provider offers
//! (sun/security/provider/SunEntries.java:259-270, JDK 25.0.1).
//!
//! Written from the specification:
//! - the permutation Keccak-p[1600, 24] (sections 3.3 and 3.4), made of the five step mappings
//!   of section 3.2 (theta, rho, pi, chi, iota);
//! - the sponge construction (section 4);
//! - the padding pad10*1 (section 5.1);
//! - the suffixes of section 6: `01` for SHA-3 and `1111` for SHAKE, which become the bytes
//!   0x06 and 0x1F with the first pad bit.
//!
//! The rotation offsets of rho and the round constants of iota are computed as sections 3.2.2
//! (Algorithm 2) and 3.2.5 (Algorithms 5 and 6) define them, not written out as tables. The tests
//! hold NIST's example values.

/// The 25 lanes of the state, `lanes[x + 5 * y]` for the lane at column x and row y; a lane's
/// bit z is bit z of the u64 (section 3.1.2 and the byte order of Appendix B.1: a string of
/// bytes fills the lanes in that order, each lane little-endian).
type State = [u64; 25];

/// Section 3.2.5, Algorithm 5: bit `t` of the output of the linear feedback shift register.
const fn rc(t: usize) -> u64 {
    if t % 255 == 0 {
        return 1;
    }
    // R[i] is bit i.
    let mut r: u16 = 1;
    let mut i = 1;
    while i <= t % 255 {
        // R = 0 || R; then R[0], R[4], R[5], R[6] take R[8] in; then R = Trunc8(R).
        r <<= 1;
        let r8 = (r >> 8) & 1;
        r ^= r8 | (r8 << 4) | (r8 << 5) | (r8 << 6);
        r &= 0xff;
        i += 1;
    }
    (r & 1) as u64
}

/// Section 3.2.5, Algorithm 6, steps 2-3: the round constant of round `ir`, where bit 2^j - 1 is
/// `rc(j + 7 ir)` for j = 0 to 6.
const fn round_constant(ir: usize) -> u64 {
    let mut lane = 0u64;
    let mut j = 0;
    while j <= 6 {
        lane |= rc(j + 7 * ir) << ((1usize << j) - 1);
        j += 1;
    }
    lane
}

const ROUND_CONSTANTS: [u64; 24] = {
    let mut out = [0u64; 24];
    let mut ir = 0;
    while ir < 24 {
        out[ir] = round_constant(ir);
        ir += 1;
    }
    out
};

/// Section 3.2.2, Algorithm 2: the rotation of each lane in rho. Lane (0, 0) stays; from
/// (x, y) = (1, 0), step t rotates by (t + 1)(t + 2) / 2 and moves on to (y, 2x + 3y mod 5).
const RHO_OFFSETS: [u32; 25] = {
    let mut out = [0u32; 25];
    let (mut x, mut y) = (1usize, 0usize);
    let mut t = 0;
    while t < 24 {
        out[x + 5 * y] = (((t + 1) * (t + 2) / 2) % 64) as u32;
        let next_y = (2 * x + 3 * y) % 5;
        x = y;
        y = next_y;
        t += 1;
    }
    out
};

/// Section 3.3: one round, Rnd(A, ir) = iota(chi(pi(rho(theta(A)))), ir).
fn round(a: &mut State, ir: usize) {
    // theta (3.2.1): each bit takes in the parities of two neighbouring columns.
    let mut c = [0u64; 5];
    for x in 0..5 {
        c[x] = a[x] ^ a[x + 5] ^ a[x + 10] ^ a[x + 15] ^ a[x + 20];
    }
    for x in 0..5 {
        let d = c[(x + 4) % 5] ^ c[(x + 1) % 5].rotate_left(1);
        for y in 0..5 {
            a[x + 5 * y] ^= d;
        }
    }
    // rho (3.2.2) and pi (3.2.3): A'[x, y] = A[(x + 3y) mod 5, x], each rotated by its offset.
    let mut b = [0u64; 25];
    for x in 0..5 {
        for y in 0..5 {
            let from = (x + 3 * y) % 5 + 5 * x;
            b[x + 5 * y] = a[from].rotate_left(RHO_OFFSETS[from]);
        }
    }
    // chi (3.2.4): A[x, y] = B[x, y] xor ((not B[x + 1, y]) and B[x + 2, y]).
    for y in 0..5 {
        for x in 0..5 {
            a[x + 5 * y] = b[x + 5 * y] ^ (!b[(x + 1) % 5 + 5 * y] & b[(x + 2) % 5 + 5 * y]);
        }
    }
    // iota (3.2.5).
    a[0] ^= ROUND_CONSTANTS[ir];
}

/// Keccak-p[1600, 24] = Keccak-f[1600] (sections 3.3 and 3.4): rounds 0 to 23.
fn keccak_f1600(a: &mut State) {
    for ir in 0..24 {
        round(a, ir);
    }
}

/// XORs `block` (at most 200 bytes) into the state from its first byte on (Appendix B.1).
fn xor_bytes(a: &mut State, block: &[u8]) {
    for (i, byte) in block.iter().enumerate() {
        a[i / 8] ^= (*byte as u64) << (8 * (i % 8));
    }
}

/// The sponge (section 4, Algorithm 8) over Keccak-f[1600] with a rate of `rate` bytes: the
/// message, then `suffix` (the domain bits with the first bit of pad10*1 after them) and the last
/// pad bit at the end of the block; `out_len` bytes are squeezed out.
fn sponge(rate: usize, suffix: u8, message: &[u8], out_len: usize) -> Vec<u8> {
    let mut a: State = [0; 25];
    let mut blocks = message.chunks_exact(rate);
    for block in &mut blocks {
        xor_bytes(&mut a, block);
        keccak_f1600(&mut a);
    }
    let mut last = vec![0u8; rate];
    let rest = blocks.remainder();
    last[..rest.len()].copy_from_slice(rest);
    last[rest.len()] ^= suffix;
    last[rate - 1] ^= 0x80;
    xor_bytes(&mut a, &last);
    keccak_f1600(&mut a);
    let mut out = Vec::with_capacity(out_len);
    loop {
        for i in 0..rate {
            if out.len() == out_len {
                return out;
            }
            out.push((a[i / 8] >> (8 * (i % 8))) as u8);
        }
        keccak_f1600(&mut a);
    }
}

/// SHA3-d (section 6.1): Keccak[c = 2d] of M || 01, d bits out.
pub(super) fn sha3(d_bytes: usize, message: &[u8]) -> Vec<u8> {
    sponge(200 - 2 * d_bytes, 0x06, message, d_bytes)
}

/// SHAKE128(M, d) (section 6.2): Keccak[256] of M || 1111.
pub(super) fn shake128(message: &[u8], out_len: usize) -> Vec<u8> {
    sponge(168, 0x1f, message, out_len)
}

/// SHAKE256(M, d) (section 6.2): Keccak[512] of M || 1111.
pub(super) fn shake256(message: &[u8], out_len: usize) -> Vec<u8> {
    sponge(136, 0x1f, message, out_len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    /// The constants of iota, as Algorithm 5 gives them, have the known first and last values
    /// (round 0: bit 0 only; round 23: 0x8000000080008008).
    #[test]
    fn round_constants_from_the_lfsr() {
        assert_eq!(ROUND_CONSTANTS[0], 1);
        assert_eq!(ROUND_CONSTANTS[1], 0x8082);
        assert_eq!(ROUND_CONSTANTS[23], 0x8000_0000_8000_8008);
    }

    /// The offsets of rho by Algorithm 2 (FIPS 202 table 2): lane (1, 0) by 1, (0, 1) by 36,
    /// (4, 4) by 14.
    #[test]
    fn rho_offsets_from_the_walk() {
        assert_eq!(RHO_OFFSETS[0], 0);
        assert_eq!(RHO_OFFSETS[1], 1);
        assert_eq!(RHO_OFFSETS[5], 36);
        assert_eq!(RHO_OFFSETS[24], 14);
    }

    /// NIST's examples for the empty message (csrc.nist.gov, "Examples with Intermediate
    /// Values", SHA-3 and SHAKE, 0-bit message).
    #[test]
    fn empty_message() {
        assert_eq!(
            hex(&sha3(28, b"")),
            "6b4e03423667dbb73b6e15454f0eb1abd4597f9a1b078e3f5b5a6bc7"
        );
        assert_eq!(
            hex(&sha3(32, b"")),
            "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a"
        );
        assert_eq!(
            hex(&sha3(48, b"")),
            "0c63a75b845e4f7d01107d852e4c2485c51a50aaaa94fc61995e71bbee983a2ac3713831264adb47fb6bd1e058d5f004"
        );
        assert_eq!(
            hex(&sha3(64, b"")),
            "a69f73cca23a9ac5c8b567dc185a756e97c982164fe25859e0d1dcc1475c80a615b2123af1f5f94c11e3e9402c3ac558f500199d95b6d3e301758586281dcd26"
        );
        assert_eq!(
            hex(&shake128(b"", 32)),
            "7f9c2ba4e88f827d616045507605853ed73b8093f6efbc88eb1a6eacfa66ef26"
        );
        assert_eq!(
            hex(&shake256(b"", 64)),
            "46b9dd2b0ba88d13233b3feb743eeb243fcd52ea62b81b82b50c27646ed5762fd75dc4ddd8c0f200cb05019d67b592f6fc821c49479ab48640292eacb3b7c4be"
        );
    }

    /// NIST's examples for the 1600-bit message of 200 bytes 0xA3: more than one block at every
    /// rate.
    #[test]
    fn message_of_200_bytes_a3() {
        let m = [0xa3u8; 200];
        assert_eq!(
            hex(&sha3(28, &m)),
            "9376816aba503f72f96ce7eb65ac095deee3be4bf9bbc2a1cb7e11e0"
        );
        assert_eq!(
            hex(&sha3(32, &m)),
            "79f38adec5c20307a98ef76e8324afbfd46cfd81b22e3973c65fa1bd9de31787"
        );
        assert_eq!(
            hex(&sha3(48, &m)),
            "1881de2ca7e41ef95dc4732b8f5f002b189cc1e42b74168ed1732649ce1dbcdd76197a31fd55ee989f2d7050dd473e8f"
        );
        assert_eq!(
            hex(&sha3(64, &m)),
            "e76dfad22084a8b1467fcf2ffa58361bec7628edf5f3fdc0e4805dc48caeeca81b7c13c30adf52a3659584739a2df46be589c51ca1a4a8416df6545a1ce8ba00"
        );
        assert_eq!(
            hex(&shake128(&m, 32)),
            "131ab8d2b594946b9c81333f9bb6e0ce75c3b93104fa3469d3917457385da037"
        );
        assert_eq!(
            hex(&shake256(&m, 64)),
            "cd8a920ed141aa0407a22d59288652e9d9f1a7ee0c1e7c1ca699424da84a904d2d700caae7396ece96604440577da4f3aa22aeb8857f961c4cd8e06f0ae6610b"
        );
    }

    /// "abc" (three bytes, inside one block) and the boundary where the padding takes a block of
    /// its own (a message of rate - 1 bytes and one of rate bytes). "abc" is NIST's example; the
    /// boundary values were computed with Python's hashlib, an independent implementation.
    #[test]
    fn short_and_block_boundary_messages() {
        assert_eq!(
            hex(&sha3(32, b"abc")),
            "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532"
        );
        assert_eq!(
            hex(&shake128(b"abc", 32)),
            "5881092dd818bf5cf8a3ddb793fbcba74097d5c526a6d35f97b83351940f2cc8"
        );
        // SHA3-256's rate is 136 bytes, SHAKE128's 168.
        assert_eq!(
            hex(&sha3(32, &[b'a'; 135])),
            "8094bb53c44cfb1e67b7c30447f9a1c33696d2463ecc1d9c92538913392843c9"
        );
        assert_eq!(
            hex(&sha3(32, &[b'a'; 136])),
            "3fc5559f14db8e453a0a3091edbd2bc25e11528d81c66fa570a4efdcc2695ee1"
        );
        assert_eq!(
            hex(&shake128(&[b'a'; 167], 32)),
            "4f5c6c53ae8190a8ff8a55b2125d28703052d10278570960c2066a905d916c34"
        );
        assert_eq!(
            hex(&shake128(&[b'a'; 168], 32)),
            "c22e11586c22b713bde373fce93314d76829de2c21d940a28eb659b8dec953a2"
        );
    }
}
