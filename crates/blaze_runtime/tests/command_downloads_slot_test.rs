//! The per-command slot (keyed by the server's output base) in which the runtime's
//! `BazelRepositoryModule.beforeCommand` leaves the download manager's settings for the command's
//! executors (`blaze_repo_rules::setup::set_command_downloads`) is emptied at the start of every
//! `beforeCommand` and at the end of every `afterCommand`, so that no command reads what another
//! command's `beforeCommand` made (also when its `beforeCommand` fails, or it creates no
//! executor).
//!
//! PORT: no Java counterpart (Java's module sets the download manager on its functions in
//! `beforeCommand`; Blaze's executors are made after it, see `setup::CommandDownloads`).

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_repo_rules::setup::{CommandDownloads, command_downloads, set_command_downloads};
use std::sync::Arc;

/// A leftover that no command may read: a rewriter that blocks every host, and a timeout scale
/// no option gives.
fn leftover() -> CommandDownloads {
    CommandDownloads {
        timeout_scaling: 7.25,
        netrc_creds: None,
        url_rewriter: blaze_repo_fetch::downloader::url_rewriter::UrlRewriter::new(
            &["leftover.cfg".to_owned()],
            &["block *".to_owned()],
        )
        .unwrap(),
        credential_factory: Arc::new(no_credentials),
    }
}

/// The leftover's credential factory, which no download may reach.
fn no_credentials(
    _: &std::collections::HashMap<
        blaze_repo_fetch::uri::JavaUri,
        blaze_repo_fetch::authandtls::Headers,
    >,
) -> Arc<dyn blaze_repo_fetch::authandtls::Credentials> {
    unreachable!("a leftover's credentials were asked for")
}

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

fn run(t: &mut BuildIntegrationTestCase, args: &[&str]) -> i32 {
    let options = options(t);
    let mut all: Vec<&str> = vec![args[0]];
    all.extend(options.iter().map(String::as_str));
    all.extend(&args[1..]);
    t.dispatch(&all).get_exit_code().get_numeric_exit_code()
}

#[test]
fn blaze_only_a_command_does_not_see_another_commands_downloads() {
    let mut t = BuildIntegrationTestCase::new();
    t.write("hello/BUILD", &["filegroup(name = 'nothing')"]);
    t.write("allow.cfg", &["allow example.com"]);
    t.write("bad.cfg", &["bogus directive here"]);
    let bin = format!("{}-bin", t.get_runtime().get_product_name());
    // The fixture's server: its slot is keyed by its output base.
    let output_base = t.get_runtime().get_workspace().get_output_base().clone();

    // A command whose beforeCommand got through: what it left is gone after its afterCommand.
    assert_eq!(
        run(&mut t, &["info", "--downloader_config=allow.cfg", &bin]),
        0
    );
    assert!(command_downloads(&output_base).is_none());

    // A leftover, then a command whose beforeCommand fails on its own config: it parsed its own
    // (the leftover's would have passed), and nothing is left after it.
    set_command_downloads(&output_base, Some(leftover()));
    assert_eq!(
        run(&mut t, &["info", "--downloader_config=bad.cfg", &bin]),
        2
    );
    assert!(command_downloads(&output_base).is_none());

    // A leftover, then a command with executors and the other config: it runs, and nothing is
    // left after it.
    set_command_downloads(&output_base, Some(leftover()));
    assert_eq!(
        run(
            &mut t,
            &["query", "--downloader_config=allow.cfg", "//hello:all"]
        ),
        0,
        "{}",
        t.out_err().err_as_latin1()
    );
    assert!(command_downloads(&output_base).is_none());
}
