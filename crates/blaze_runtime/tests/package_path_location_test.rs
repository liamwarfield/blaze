//! Locations under a `--package_path` root outside the workspace, printed with
//! `--attempt_to_print_relative_paths`.
//!
//! PORT: no Java counterpart (ui_test.sh covers only locations under the workspace).

use blaze_buildtool_testing::BuildIntegrationTestCase;

/// The UI prints a location under a package path root relative to that root
/// (LocationPrinter.java:59-64) once the command has posted its package locator
/// (SkyframeExecutor.java:1762, taken by UiEventHandler.java:772); a root outside the workspace
/// is the case the workspace prefix does not cover. The oracle (9.3.2) prints
/// `DEBUG: pkg/BUILD:1:6: from the other root` for this workspace.
///
/// PORT: no Java counterpart (ui_test.sh covers only locations under the workspace).
#[test]
fn blaze_only_a_location_under_a_package_path_root_outside_the_workspace_is_relative_to_it() {
    let mut t = BuildIntegrationTestCase::new();
    let other_root = t
        .get_workspace()
        .parent()
        .expect("the test root")
        .join("other_root");
    std::fs::create_dir_all(other_root.join("pkg")).unwrap();
    std::fs::write(
        other_root.join("pkg/BUILD"),
        "print('from the other root')\nfilegroup(name = 'x')\n",
    )
    .unwrap();
    let package_path = format!("--package_path=%workspace%:{}", other_root.display());
    t.add_options(&[
        "--nobuild",
        "--attempt_to_print_relative_paths",
        &package_path,
    ]);
    let built = t.build_target(&["//pkg:x"]).is_success();
    let err = t.out_err().err_as_latin1();
    assert!(built, "{err}");
    assert!(err.contains("DEBUG: pkg/BUILD:1:"), "{err}");
    assert!(
        !err.contains(&format!("{}/pkg/BUILD", other_root.display())),
        "{err}"
    );
}
