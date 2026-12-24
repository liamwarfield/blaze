//! With an output base that is not the default one and no `--repository_cache`, a command's
//! downloads go to `<output_user_root>/cache/repos/v1`, the repository cache
//! `BazelRepositoryModule.beforeCommand` sets when the option is unset
//! (BazelRepositoryModule.java:322-330). The runtime's executors take the server's output user
//! root for it (blaze_runtime query.rs, info.rs).
//!
//! PORT: no Java test covers it; the expected path is the Java's. The harness's output base
//! (`<root>/output_base`) is not the default one (`<output_user_root>/<md5 of the workspace>`),
//! and its output user root is `<root>`. The download is a `file://` URL with its sha256, so it
//! needs no network and lands in the repository cache's content-addressable store
//! (`content_addressable/sha256/<hash>/file`, blaze_repo_fetch download_cache.rs).

use blaze_buildtool_testing::BuildIntegrationTestCase;

const PAYLOAD: &str = "se-c2 payload\n";
/// The sha256 of [`PAYLOAD`].
const PAYLOAD_SHA256: &str = "62b9d81228e521b5208ce4ce0f10ae692523e03dbeeba4f7d17dd76ec47d8c8f";

/// A query that fetches a repository whose rule downloads a file, without
/// `--repository_cache`: the file is in the content-addressable store under the output user
/// root.
#[test]
fn blaze_only_default_repository_cache_is_under_the_output_user_root() {
    let mut t = BuildIntegrationTestCase::new();
    let payload = t.get_workspace().parent().unwrap().join("payload/data.txt");
    std::fs::create_dir_all(payload.parent().unwrap()).unwrap();
    std::fs::write(&payload, PAYLOAD).unwrap();
    t.write(
        "def.bzl",
        &[
            "def _impl(rctx):",
            "    rctx.download(url = rctx.attr.url, output = 'data.txt', sha256 = rctx.attr.sha256)",
            "    rctx.file('BUILD', \"exports_files(['data.txt'])\")",
            "",
            "repo = repository_rule(",
            "    implementation = _impl,",
            "    attrs = {'url': attr.string(), 'sha256': attr.string()},",
            ")",
        ],
    );
    t.write("BUILD", &[]);
    t.write(
        "MODULE.bazel",
        &[
            "repo = use_repo_rule('//:def.bzl', 'repo')",
            &format!(
                "repo(name = 'dl', url = 'file://{}', sha256 = '{PAYLOAD_SHA256}')",
                payload.display()
            ),
        ],
    );
    // The fixture's options that `query` takes, but for its `--repository_cache`.
    let mut args: Vec<String> = vec!["query".to_owned()];
    args.extend(
        t.get_options()
            .iter()
            .filter(|o| {
                o.starts_with("--override_repository=")
                    || o.starts_with("--incompatible_autoload_externally=")
                    || *o == "--color=no"
                    || *o == "--curses=no"
            })
            .cloned(),
    );
    args.push("@@+repo+dl//:data.txt".to_owned());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let code = t.dispatch(&args).get_exit_code().get_numeric_exit_code();
    assert_eq!(code, 0, "{}", t.out_err().err_as_latin1());
    let output_user_root = t.get_output_base().parent().unwrap().to_path_buf();
    let cached = output_user_root
        .join("cache/repos/v1/content_addressable/sha256")
        .join(PAYLOAD_SHA256)
        .join("file");
    assert_eq!(
        std::fs::read_to_string(&cached).ok().as_deref(),
        Some(PAYLOAD),
        "{}",
        cached.display()
    );
}
