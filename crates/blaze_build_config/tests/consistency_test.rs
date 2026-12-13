//! Port of src/test/java/com/google/devtools/build/lib/packages/semantics/ConsistencyTest.java:
//! the flow of flags from `BuildLanguageOptions` to `StarlarkSemantics`
//! (`BuildLanguageOptions.toStarlarkSemantics`, blaze_build_config `top_level::to_starlark_semantics`).
//!
//! The test's other methods are elsewhere: `checkDefaultsMatch` and `canGetBuilderFromInstance`
//! in blaze_optdefs `command/build_language_options.rs`; `serializationRoundTrip` is not
//! applicable (root, 2026-12-04: StarlarkSemantics serialization).

use blaze_build_config::top_level::to_starlark_semantics;
use blaze_optdefs::command::build_language_options::BuildLanguageOptions;
use blaze_options::{OptionsClass, OptionsParser};
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::semantics::Utf8EnforcementMode;
use blaze_starlark::syntax::java::ast::java_double_to_string;

// Java: com/google/devtools/build/lib/packages/semantics/ConsistencyTest.java:60 ConsistencyTest.NUM_RANDOM_TRIALS
const NUM_RANDOM_TRIALS: i64 = 10;

/// `java.util.Random` with a seed: a 48-bit linear congruential generator and the four methods
/// the test calls. The class documentation binds every Java implementation to these algorithms,
/// so a seed gives the same numbers on any JDK (JDK 25.0.1 java/util/Random.java:47-52, read
/// from the remotejdk25 src.zip on disk). Followed: the seed set-up (Random.java:389), the state
/// update of `next` (:418), and the specified behaviour of `nextInt(bound)` (:502), `nextLong`
/// (:571), `nextBoolean` (:598) and `nextDouble` (:665).
// Java (JDK): java/util/Random.java Random
struct JavaRandom {
    seed: u64,
}

impl JavaRandom {
    const MULTIPLIER: u64 = 0x5DEECE66D;
    const ADDEND: u64 = 0xB;
    const MASK: u64 = (1 << 48) - 1;

    /// `new Random(seed)`: the seed mixed with the multiplier and cut to 48 bits
    /// (`initialScramble`, Random.java:357).
    fn new(seed: i64) -> JavaRandom {
        JavaRandom {
            seed: (seed as u64 ^ Self::MULTIPLIER) & Self::MASK,
        }
    }

    /// `next(bits)` (Random.java:432).
    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self
            .seed
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::ADDEND)
            & Self::MASK;
        (self.seed >> (48 - bits)) as i64 as i32
    }

    /// `nextBoolean()` (Random.java:610): whether a one-bit draw is non-zero.
    fn next_boolean(&mut self) -> bool {
        self.next(1) != 0
    }

    /// `nextInt(bound)` (Random.java:549).
    fn next_int(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        let mut r = self.next(31);
        let m = bound - 1;
        if (bound & m) == 0 {
            r = ((i64::from(bound) * i64::from(r)) >> 31) as i32;
        } else {
            let mut u = r;
            loop {
                r = u % bound;
                if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                    break;
                }
                u = self.next(31);
            }
        }
        r
    }

    /// `nextLong()` (Random.java:584): a 32-bit draw as the high half, plus a second 32-bit draw
    /// taken as signed.
    fn next_long(&mut self) -> i64 {
        let high = i64::from(self.next(32)) << 32;
        high.wrapping_add(i64::from(self.next(32)))
    }

    /// `nextDouble()` (Random.java:691): a 26-bit and a 27-bit draw joined into 53 bits, scaled
    /// into [0, 1).
    fn next_double(&mut self) -> f64 {
        let high = i64::from(self.next(26)) << 27;
        (high + i64::from(self.next(27))) as f64 * (1.0 / (1u64 << 53) as f64)
    }
}

/// `BuildLanguageOptions.Utf8EnforcementMode.values()`, in declaration order
/// (BuildLanguageOptions.java:813).
const UTF8_ENFORCEMENT_MODES: [(&str, Utf8EnforcementMode); 3] = [
    ("off", Utf8EnforcementMode::Off),
    ("warning", Utf8EnforcementMode::Warning),
    ("error", Utf8EnforcementMode::Error),
];

/// A `BuildLanguageOptions` with random fields. Takes from `rand` in the same order (for the same
/// fields) as [`build_random_semantics`].
// Java: com/google/devtools/build/lib/packages/semantics/ConsistencyTest.java:124 ConsistencyTest.buildRandomOptions
fn build_random_options(rand: &mut JavaRandom) -> BuildLanguageOptions {
    let mut b = |name: &str| format!("--{name}={}", rand.next_boolean());
    let mut args = vec![
        // <== Add new options here in alphabetic order ==>
        b("experimental_disable_external_package"),
        b("experimental_sibling_repository_layout"),
    ];
    args.push(format!(
        "--experimental_builtins_bzl_path={}",
        java_double_to_string(rand.next_double())
    ));
    let mut b = |name: &str| format!("--{name}={}", rand.next_boolean());
    args.extend([
        b("experimental_builtins_dummy"),
        b("experimental_bzl_visibility"),
        b("experimental_enable_android_migration_apis"),
        b("experimental_single_package_toolchain_binding"),
        b("experimental_isolated_extension_usages"),
        b("incompatible_no_implicit_watch_label"),
        b("experimental_google_legacy_api"),
        b("experimental_platforms_api"),
        b("incompatible_allow_tags_propagation"), // flag, Java names differ
        b("experimental_cc_shared_library"),
        b("experimental_repo_remote_exec"),
        b("experimental_dormant_deps"),
        b("force_starlark_stack_trace"),
        b("incompatible_always_check_depset_elements"),
        b("incompatible_check_external_repo_source_dir_package_boundary"),
        b("incompatible_disallow_empty_glob"),
        b("incompatible_do_not_split_linking_cmdline"),
        b("incompatible_enable_deprecated_label_apis"),
    ]);
    args.push(format!(
        "--incompatible_enforce_starlark_utf8={}",
        UTF8_ENFORCEMENT_MODES[rand.next_int(UTF8_ENFORCEMENT_MODES.len() as i32) as usize].0
    ));
    let mut b = |name: &str| format!("--{name}={}", rand.next_boolean());
    args.extend([
        b("incompatible_locations_prefers_executable"),
        b("incompatible_no_attr_license"),
        b("incompatible_no_implicit_file_export"),
        b("incompatible_no_rule_outputs_param"),
        b("incompatible_run_shell_command_string"),
        b("incompatible_use_cc_configure_from_rules_cc"),
        b("incompatible_unambiguous_label_stringification"),
        b("incompatible_resolve_select_keys_eagerly"),
        b("internal_starlark_flag_test_canary"),
        b("internal_starlark_utf_8_byte_strings"),
    ]);
    args.push(format!("--max_computation_steps={}", rand.next_long()));
    parse_options(&args)
}

/// A `StarlarkSemantics` with random fields. Takes from `rand` in the same order (for the same
/// fields) as [`build_random_options`]. Java starts from `StarlarkSemantics.builder()` (every
/// key at its default); every key not set here has the same default as its option, so
/// `StarlarkSemantics::default()` stands for it.
// Java: com/google/devtools/build/lib/packages/semantics/ConsistencyTest.java:170 ConsistencyTest.buildRandomSemantics
fn build_random_semantics(rand: &mut JavaRandom) -> StarlarkSemantics {
    let mut s = StarlarkSemantics::default();
    // <== Add new options here in alphabetic order ==>
    s.experimental_disable_external_package = rand.next_boolean();
    s.experimental_sibling_repository_layout = rand.next_boolean();
    s.experimental_builtins_bzl_path = java_double_to_string(rand.next_double());
    s.experimental_builtins_dummy = rand.next_boolean();
    s.experimental_bzl_visibility = rand.next_boolean();
    s.experimental_enable_android_migration_apis = rand.next_boolean();
    s.experimental_single_package_toolchain_binding = rand.next_boolean();
    s.experimental_isolated_extension_usages = rand.next_boolean();
    s.incompatible_no_implicit_watch_label = rand.next_boolean();
    s.experimental_google_legacy_api = rand.next_boolean();
    s.experimental_platforms_api = rand.next_boolean();
    s.incompatible_allow_tags_propagation = rand.next_boolean();
    s.experimental_cc_shared_library = rand.next_boolean();
    s.experimental_repo_remote_exec = rand.next_boolean();
    s.experimental_dormant_deps = rand.next_boolean();
    // StarlarkSemantics.FORCE_STARLARK_STACK_TRACE
    s.force_starlark_stack_trace = rand.next_boolean();
    s.incompatible_always_check_depset_elements = rand.next_boolean();
    s.incompatible_check_external_repo_source_dir_package_boundary = rand.next_boolean();
    s.incompatible_disallow_empty_glob = rand.next_boolean();
    s.incompatible_do_not_split_linking_cmdline = rand.next_boolean();
    s.incompatible_enable_deprecated_label_apis = rand.next_boolean();
    s.incompatible_enforce_starlark_utf8 =
        UTF8_ENFORCEMENT_MODES[rand.next_int(UTF8_ENFORCEMENT_MODES.len() as i32) as usize].1;
    s.incompatible_locations_prefers_executable = rand.next_boolean();
    s.incompatible_no_attr_license = rand.next_boolean();
    s.incompatible_no_implicit_file_export = rand.next_boolean();
    s.incompatible_no_rule_outputs_param = rand.next_boolean();
    s.incompatible_run_shell_command_string = rand.next_boolean();
    s.incompatible_use_cc_configure_from_rules_cc = rand.next_boolean();
    s.incompatible_unambiguous_label_stringification = rand.next_boolean();
    s.incompatible_resolve_select_keys_eagerly = rand.next_boolean();
    // StarlarkSemantics.PRINT_TEST_MARKER ("-internal_starlark_flag_test_canary")
    s.internal_starlark_flag_test_canary = rand.next_boolean();
    // StarlarkSemantics.INTERNAL_BAZEL_ONLY_UTF_8_BYTE_STRINGS
    s.internal_starlark_utf_8_byte_strings = rand.next_boolean();
    s.max_computation_steps = rand.next_long();
    s
}

// Java: com/google/devtools/build/lib/packages/semantics/ConsistencyTest.java:217 ConsistencyTest.parseOptions
fn parse_options(args: &[String]) -> BuildLanguageOptions {
    let mut parser = OptionsParser::builder()
        .options_classes(&[BuildLanguageOptions::class()])
        .allow_residue(false)
        .build()
        .unwrap();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    parser
        .parse(&args)
        .unwrap_or_else(|e| panic!("{}", e.get_message()));
    parser.get_options::<BuildLanguageOptions>().unwrap()
}

/// A randomly generated `BuildLanguageOptions` converts to a `StarlarkSemantics` with the same
/// field values.
// Java: com/google/devtools/build/lib/packages/semantics/ConsistencyTest.java:67 ConsistencyTest.optionsToSemantics
#[test]
fn options_to_semantics() {
    for i in 0..NUM_RANDOM_TRIALS {
        let seed = i;
        let options = build_random_options(&mut JavaRandom::new(seed));
        let semantics = build_random_semantics(&mut JavaRandom::new(seed));
        let semantics_from_options = to_starlark_semantics(&options);
        assert_eq!(semantics_from_options, semantics, "seed {seed}");
    }
}

/// The generator gives the JDK's numbers. Probed on JDK 25.0.1 (the remotejdk25 on disk,
/// config-cluster jrandom/R.java, 2026-12-13): `new Random(0).nextBoolean()` true,
/// `new Random(0).nextLong()` -4962768465676381896, `new Random(0).nextDouble()`
/// 0.730967787376657, `new Random(42).nextInt(3)` 2, `new Random(42).nextInt(10)` 0.
#[test]
fn java_random_gives_the_jdk_sequence() {
    assert!(JavaRandom::new(0).next_boolean());
    assert_eq!(JavaRandom::new(0).next_long(), -4962768465676381896);
    assert_eq!(
        java_double_to_string(JavaRandom::new(0).next_double()),
        "0.730967787376657"
    );
    assert_eq!(JavaRandom::new(42).next_int(3), 2);
    assert_eq!(JavaRandom::new(42).next_int(10), 0);
}
