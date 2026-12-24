//! `blaze_util::java_random` against `data/java_random/expected.txt`: what `java.util.Random` and
//! `Collections.shuffle(List, Random)` give on the oracle's embedded JDK, recorded by
//! `scripts/java-random/record`. Every row starts from a fresh `Random(seed)`.

use blaze_util::java_random::{Random, shuffle};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

fn read_expected() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/java_random/expected.txt"
    );
    std::fs::read_to_string(path).unwrap()
}

/// The values one `seed` row asks for, printed as the record prints them.
fn compute(seed: i64, kind: &str, args: &[&str], count: usize) -> Vec<String> {
    let r = Random::new(seed);
    match kind {
        "nextInt" => (0..count).map(|_| r.next_int().to_string()).collect(),
        "nextIntBound" => {
            let bound: i32 = args[0].parse().unwrap();
            (0..count)
                .map(|_| r.next_int_bound(bound).to_string())
                .collect()
        }
        "nextBoolean" => (0..count).map(|_| r.next_boolean().to_string()).collect(),
        "nextLong" => (0..count).map(|_| r.next_long().to_string()).collect(),
        "nextDoubleBits" => (0..count)
            .map(|_| (r.next_double().to_bits() as i64).to_string())
            .collect(),
        "nextBytes" => {
            let len: usize = args[0].parse().unwrap();
            let mut bytes = vec![0u8; len];
            r.next_bytes(&mut bytes);
            bytes.iter().map(|&b| (b as i8).to_string()).collect()
        }
        "shuffle" => {
            let n: i32 = args[0].parse().unwrap();
            let mut list: Vec<i32> = (0..n).collect();
            shuffle(&mut list, &r);
            list.iter().map(|x| x.to_string()).collect()
        }
        "setSeed" => {
            let reseed: i64 = args[0].parse().unwrap();
            assert_eq!(args[1], "nextInt");
            r.next_int();
            r.next_int();
            r.next_int();
            r.set_seed(reseed);
            (0..count).map(|_| r.next_int().to_string()).collect()
        }
        other => panic!("unknown row kind {other}"),
    }
}

#[test]
fn blaze_only_sequences_match_the_jdk_record() {
    let expected = read_expected();
    let mut checked = 0;
    for line in expected.lines() {
        let cells: Vec<&str> = line.split('\t').collect();
        if cells[0] != "seed" {
            continue;
        }
        let seed: i64 = cells[1].parse().unwrap();
        let kind = cells[2];
        let n_args = match kind {
            "nextInt" | "nextBoolean" | "nextLong" | "nextDoubleBits" => 0,
            "nextIntBound" | "nextBytes" | "shuffle" => 1,
            "setSeed" => 2,
            other => panic!("unknown row kind {other} in {line:?}"),
        };
        let args = &cells[3..3 + n_args];
        let values: Vec<String> = cells[3 + n_args..].iter().map(|s| s.to_string()).collect();
        assert_eq!(
            compute(seed, kind, args, values.len()),
            values,
            "row {line:?}"
        );
        checked += 1;
    }
    // 7 seeds, each with 1 nextInt, 8 bounds, 1 nextBoolean, 1 nextLong, 1 nextDoubleBits,
    // 10 nextBytes, 7 shuffles and 1 setSeed row.
    assert_eq!(checked, 7 * 30);
}

#[test]
fn blaze_only_a_bound_that_is_not_positive_panics_as_recorded() {
    let expected = read_expected();
    let mut checked = 0;
    for line in expected.lines() {
        let cells: Vec<&str> = line.split('\t').collect();
        if cells[0] != "badBound" {
            continue;
        }
        let bound: i32 = cells[1].parse().unwrap();
        let simple_class = cells[2].rsplit('.').next().unwrap();
        let payload =
            catch_unwind(AssertUnwindSafe(|| Random::new(0).next_int_bound(bound))).unwrap_err();
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap();
        assert_eq!(message, format!("{simple_class}: {}", cells[3]), "{line}");
        checked += 1;
    }
    assert_eq!(checked, 2);
}

/// Four threads drawing from one shared instance get, together, exactly the values one thread
/// drawing the same number in a row gets: no draw is lost or repeated.
#[test]
fn blaze_only_a_shared_instance_loses_no_draw() {
    const PER_THREAD: usize = 10_000;
    let shared = Arc::new(Random::new(88));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let r = Arc::clone(&shared);
            std::thread::spawn(move || (0..PER_THREAD).map(|_| r.next_int()).collect::<Vec<_>>())
        })
        .collect();
    let mut together: Vec<i32> = handles
        .into_iter()
        .flat_map(|h| h.join().unwrap())
        .collect();
    let sequential = Random::new(88);
    let mut alone: Vec<i32> = (0..4 * PER_THREAD).map(|_| sequential.next_int()).collect();
    together.sort_unstable();
    alone.sort_unstable();
    assert_eq!(together, alone);
}
