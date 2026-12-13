//! Port of `src/test/java/com/google/devtools/build/lib/rules/python/PythonConfigurationTest.java`
//! (a `ConfigurationTestCase`).

use std::sync::Arc;

use blaze_optdefs::fragment::python_options::PythonOptions;
use blaze_options::TriState;

use crate::testing::configuration_test_case::ConfigurationTestCase;

// Java: src/test/java/com/google/devtools/build/lib/rules/python/PythonConfigurationTest.java:33 PythonConfigurationTest.getExec_copiesMostValues
#[test]
fn get_exec_copies_most_values() {
    let mut t = ConfigurationTestCase::new();
    let options = t.parse_build_options_with_starlark(
        /* starlark_options= */ &[],
        &[
            "--build_python_zip=true",
            "--experimental_py_binaries_include_label=true",
        ],
    );

    let exec = t.exec_options(&Arc::new(options));
    let exec_opts = exec.get::<PythonOptions>().expect("PythonOptions");

    assert_eq!(exec_opts.build_python_zip, TriState::YES);
    assert!(exec_opts.include_label_in_py_binaries_linkstamp);
}
