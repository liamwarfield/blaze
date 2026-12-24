//! `byte[] data = new byte[size]; new Random(seed).nextBytes(data);`, for the tests that draw
//! their data so.

/// `byte[] data = new byte[size]; new Random(seed).nextBytes(data);`
pub fn random_bytes(seed: i64, size: usize) -> Vec<u8> {
    let mut data = vec![0u8; size];
    blaze_util::java_random::Random::new(seed).next_bytes(&mut data);
    data
}
