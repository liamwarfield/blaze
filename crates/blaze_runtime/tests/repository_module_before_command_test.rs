//! The checks of `BazelRepositoryModule.beforeCommand` fail the command in the module, before
//! any executor, for every command (BazelRepositoryModule.java:276-681; the dispatcher reports
//! them, BlazeCommandDispatcher.java:635-638).
//!
//! The downloader-config case follows the oracle record
//! ~/.cache/blaze/work/server-5/probe-p1/oracle-p1b.txt (sha256
//! 51feb02495b4271be7c29d86482e01a8cc3cba02c28d56a0bd3b11199b5ce265, made by
//! ~/.cache/blaze/work/server-5/probe-p1/run-p1b.sh): `info`, `query` and `build` with
//! `--downloader_config=bad-downloader.cfg` (one line, "bogus directive here") each exit 2 with
//! "ERROR: Failed to parse downloader config at bad-downloader.cfg:1: Unable to parse: bogus
//! directive here", and the server lives on. Neither the scale-timeouts warning nor the netrc
//! warning appears in that record (its input triggers neither).

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_protos::failure_details::external_repository::Code;
use blaze_protos::failure_details::failure_detail::Category;

const BAD_CONFIG_ERROR: &str = "Failed to parse downloader config at bad-downloader.cfg:1: Unable \
                                to parse: bogus directive here";
const SCALE_WARNING: &str =
    "Ignoring request to scale timeouts for repositories by a non-positive factor";

/// The fixture's repository cache and its `@bazel_tools` (the harness has no install base's).
fn options(t: &BuildIntegrationTestCase) -> Vec<String> {
    let repository_cache = t
        .get_options()
        .iter()
        .find(|o| o.starts_with("--repository_cache="))
        .cloned()
        .expect("the fixture's --repository_cache option");
    vec![
        repository_cache,
        "--override_repository=bazel_tools=embedded_tools".to_owned(),
    ]
}

fn fixture() -> BuildIntegrationTestCase {
    let t = BuildIntegrationTestCase::new();
    t.write("hello/x.txt", &["x"]);
    t.write(
        "hello/BUILD",
        &[
            "genrule(",
            "    name = 'target',",
            "    srcs = ['x.txt'],",
            "    outs = ['out'],",
            "    cmd = 'cat $(SRCS) > $@',",
            ")",
        ],
    );
    t
}

/// `args[0]`, the fixture's [`options`], then the rest of `args`: the exit code.
fn run(t: &mut BuildIntegrationTestCase, args: &[&str]) -> i32 {
    let options = options(t);
    let mut all: Vec<&str> = vec![args[0]];
    all.extend(options.iter().map(String::as_str));
    all.extend(&args[1..]);
    t.dispatch(&all).get_exit_code().get_numeric_exit_code()
}

/// The last command's stderr lines that start with `prefix`. A module's `beforeCommand` error is
/// printed with the dispatcher's early exit (its stored module events), not posted to the
/// reporter, so the output is where it is seen; warnings are counted there too, where every
/// handler's copy ends up once.
fn lines(t: &BuildIntegrationTestCase, prefix: &str) -> Vec<String> {
    t.out_err()
        .err_as_latin1()
        .lines()
        .filter(|l| l.starts_with(prefix))
        .map(str::to_owned)
        .collect()
}

fn external_repository_code(t: &BuildIntegrationTestCase) -> Option<i32> {
    let detail = t
        .get_last_command_result()
        .and_then(|r| r.get_failure_detail())
        .cloned()?;
    match detail.category {
        Some(Category::ExternalRepository(e)) => Some(e.code),
        _ => None,
    }
}

/// The downloader config's check in `beforeCommand` (BazelRepositoryModule.java:432-445) fails
/// `info`, `query` and `build` alike, before any executor, and the server lives on.
/// PORT: no Java test covers it; the expectations are the oracle record's (see the file's doc).
#[test]
fn blaze_only_bad_downloader_config_fails_info_query_and_build_in_before_command() {
    let mut t = fixture();
    t.write("bad-downloader.cfg", &["bogus directive here"]);
    let bin = format!("{}-bin", t.get_runtime().get_product_name());
    let config = "--downloader_config=bad-downloader.cfg";
    for args in [
        vec!["info", config, bin.as_str()],
        vec!["query", config, "//hello:all"],
        vec!["build", "--jobs=4", config, "//hello:target"],
    ] {
        let code = run(&mut t, &args);
        let errors = lines(&t, "ERROR: ");
        assert_eq!(code, 2, "{}: {errors:?}", args[0]);
        assert_eq!(
            errors,
            vec![format!("ERROR: {BAD_CONFIG_ERROR}")],
            "{}",
            args[0]
        );
        assert_eq!(
            external_repository_code(&t),
            Some(Code::BadDownloaderConfig as i32),
            "{}",
            args[0]
        );
    }
    // The server lives on (the oracle's next command found it running): one more command.
    let code = run(&mut t, &["info", &bin]);
    assert_eq!(code, 0, "{}", t.out_err().err_as_latin1());
}

/// The warning for a scale of the repository timeouts that is not positive
/// (BazelRepositoryModule.java:309-318) is given once per command.
/// PORT: no Java test covers it. Java gives the warning once per command, in beforeCommand; a
/// build-phase command creates two executors in Blaze (the dispatcher's sync and the command's
/// own), which read what the module made instead of giving the warning again.
#[test]
fn blaze_only_non_positive_timeout_scale_is_warned_once_per_command() {
    let mut t = fixture();
    let code = run(
        &mut t,
        &[
            "build",
            "--jobs=4",
            "--nobuild",
            "--experimental_scale_timeouts=0",
            "//hello:target",
        ],
    );
    assert_eq!(code, 0, "{}", t.out_err().err_as_latin1());
    assert_eq!(
        lines(&t, "WARNING: ")
            .iter()
            .filter(|w| **w == format!("WARNING: {SCALE_WARNING}"))
            .count(),
        1,
        "{}",
        t.out_err().err_as_latin1()
    );
}

/// A credential helper that cannot be found makes `beforeCommand` report the error and leave a
/// pending exit with the module environment (BazelRepositoryModule.java:447-480), which the
/// dispatcher reports when the command environment's `beforeCommand` throws it
/// (BlazeCommandDispatcher.java:635-638).
/// PORT: no Java test covers it. The expectations are the oracle record
/// ~/.cache/blaze/work/server-5/probe-p1/oracle-p2b.txt (sha256
/// 836d5a17d1f272ff6e9d7c73213fc094ea25e1694456ca18e6ea14c275deeeb3, made by
/// ~/.cache/blaze/work/server-5/probe-p1/run-p2b.sh): `info` with
/// `--credential_helper=no-such-credential-helper-for-blaze` and the client's PATH
/// `/usr/bin:/bin` exits 2, and its only ERROR lines are "Could not find file with name
/// 'no-such-credential-helper-for-blaze' on PATH '/usr/bin:/bin'" and "Error initializing
/// credential helper". The harness passes no client environment, so the PATH is given with
/// `--client_env`.
#[test]
fn blaze_only_credential_helper_init_error_exits_through_the_module_environment() {
    let mut t = fixture();
    let bin = format!("{}-bin", t.get_runtime().get_product_name());
    let code = run(
        &mut t,
        &[
            "info",
            "--client_env=PATH=/usr/bin:/bin",
            "--credential_helper=no-such-credential-helper-for-blaze",
            &bin,
        ],
    );
    let errors = lines(&t, "ERROR: ");
    assert_eq!(code, 2, "{errors:?}");
    assert_eq!(
        errors,
        vec![
            "ERROR: Could not find file with name 'no-such-credential-helper-for-blaze' on PATH \
             '/usr/bin:/bin'"
                .to_owned(),
            "ERROR: Error initializing credential helper".to_owned(),
        ]
    );
    assert_eq!(
        external_repository_code(&t),
        Some(Code::CredentialsInitFailure as i32)
    );
}
