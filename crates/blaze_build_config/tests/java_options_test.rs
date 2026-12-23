//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaOptionsTest.java`.

use std::sync::Arc;

use blaze_optdefs::fragment::java_options::JavaOptions;
use blaze_sky_top::testing::BuildViewTestCase;
use blaze_sky_top::testing::build_view_test_case::exec_options;

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaOptionsTest.java:30 JavaOptionsTest.hostJavacOptions
#[test]
fn host_javac_options() {
    let mut t = BuildViewTestCase::new();
    let mut options = (**t.get_target_configuration().get_options()).clone();
    {
        let java_options = options
            .get_mut::<JavaOptions>()
            .expect("JavaOptions in the target configuration");
        java_options.javac_opts = vec!["-XDtarget".to_owned()];
        java_options.host_javac_opts = vec!["-XDhost".to_owned()];
    }

    let handler = t.event_handler();
    let exec_options = exec_options(t.skyframe_executor(), &Arc::new(options), handler);
    let exec_java_options = exec_options
        .get::<JavaOptions>()
        .expect("JavaOptions in the exec configuration");
    assert!(
        exec_java_options.javac_opts.contains(&"-XDhost".to_owned()),
        "FAILED: javac_opts {:?}",
        exec_java_options.javac_opts
    );
    assert!(
        exec_java_options
            .host_javac_opts
            .contains(&"-XDhost".to_owned()),
        "FAILED: host_javac_opts {:?}",
        exec_java_options.host_javac_opts
    );
}
