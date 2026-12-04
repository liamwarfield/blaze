//! The parallelism of the execution phase with many top-level targets (review of incremental
//! builds round 5, R5-1). Blaze-only test (no JUnit class at the pin times a build); the
//! workspace and the oracle's times are the reviewer's (`~/.cache/blaze/work/review-i3-5/probe.py`,
//! sequences `par`, `parthr`, `par30`): 24 genrules `s0..s23` of `sleep 1`, a genrule `L` that
//! reads them all, and genrules `r0..r119` that each read `L`; `build --jobs=8` after `clean`.
//! The oracle takes 3.2 s for one target and 3.6 s for 120; the 24 sleeps run 8 at a time.
//!
//! The bound is generous (the one-target time plus 12 s, see [`assert_parallel`]), so that only a
//! build that runs the sleeps one at a time (24 s) fails it.

use std::time::{Duration, Instant};

use blaze_buildtool_testing::BuildIntegrationTestCase;

fn par_build() -> Vec<String> {
    let mut b: Vec<String> = (0..24)
        .map(|i| {
            format!(
                "genrule(name = \"s{i}\", outs = [\"s{i}.out\"], cmd = \"sleep 1; echo {i} > $@\")"
            )
        })
        .collect();
    let srcs: Vec<String> = (0..24).map(|i| format!("\":s{i}\"")).collect();
    b.push(format!(
        "genrule(name = \"L\", srcs = [{}], outs = [\"L.out\"], cmd = \"cat $(SRCS) > $@\")",
        srcs.join(", ")
    ));
    b.extend((0..120).map(|i| {
        format!(
            "genrule(name = \"r{i}\", srcs = [\":L\"], outs = [\"r{i}.out\"], cmd = \"cat $< > $@; echo {i} >> $@\")"
        )
    }));
    b
}

fn timed_clean_build(t: &mut BuildIntegrationTestCase, targets: &[String]) -> Duration {
    // `clean` takes none of the fixture's build options.
    let clean = t.dispatch(&["clean", "--color=no", "--curses=no"]).clone();
    assert!(
        clean.is_success(),
        "clean: {:?}",
        clean.get_failure_detail()
    );
    let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
    let start = Instant::now();
    let result = t.build_target(&targets).clone();
    let elapsed = start.elapsed();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());
    elapsed
}

fn time_with_targets(skymeld_overlap: Option<u32>, counts: &[usize]) -> Vec<(usize, Duration)> {
    let mut t = BuildIntegrationTestCase::new();
    // The sleeps use no CPU; the local resources are set to the jobs so that the resource
    // manager (whose default is the CPUs the test process sees, often two under the capped test
    // runner) is not what limits the build.
    t.add_options(&["--jobs=8", "--local_resources=cpu=8"]);
    if let Some(p) = skymeld_overlap {
        t.add_options(&[&format!(
            "--experimental_skymeld_analysis_overlap_percentage={p}"
        )]);
    }
    let lines = par_build();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.write("par/BUILD", &lines);
    // Loads the package and the toolchains once, so that the timed builds compare execution.
    let warm = t.build_target(&["//par:s0"]).clone();
    assert!(warm.is_success(), "{:?}", warm.get_failure_detail());
    counts
        .iter()
        .map(|&n| {
            let targets: Vec<String> = (0..n).map(|i| format!("//par:r{i}")).collect();
            (n, timed_clean_build(&mut t, &targets))
        })
        .collect()
}

/// Each build after `clean` pays the same fixed cost (in this in-process fixture, about 8 s of
/// loading after `clean`, beside the 3 s of the parallel sleeps); the 24 sleeps run one at a time
/// add at least 21 s to it. So N targets must take less than the one-target time plus 12 s (half
/// of the sequential cost).
fn assert_parallel(times: &[(usize, Duration)]) {
    // The measured times, for the test's log (`--nocapture`).
    eprintln!("top-level targets and wall times: {times:?}");
    let (_, one) = times[0];
    for &(n, time) in &times[1..] {
        assert!(
            time < one + Duration::from_secs(12),
            "{n} top-level targets took {time:?}, one took {one:?}: the actions below the \
             shared dependency did not run in parallel ({times:?})"
        );
    }
}

/// The default overlap (100): the gate opens at once.
#[test]
fn many_top_level_targets_keep_the_jobs_parallel() {
    assert_parallel(&time_with_targets(None, &[1, 30, 120]));
}

/// Overlap 0: every completion key stalls until all targets are analyzed.
#[test]
fn many_top_level_targets_keep_the_jobs_parallel_at_overlap_0() {
    assert_parallel(&time_with_targets(Some(0), &[1, 30]));
}
