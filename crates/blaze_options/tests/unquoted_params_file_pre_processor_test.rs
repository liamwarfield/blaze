//! Port of src/test/java/com/google/devtools/common/options/UnquotedParamsFilePreProcessorTest.java.
// Java: src/test/java/com/google/devtools/common/options/UnquotedParamsFilePreProcessorTest.java

mod params_support;

use blaze_options::params_file_pre_processor::UnquotedParamsFilePreProcessor;
use params_support::{new_file_system, pre_process, write_lines};

// Java: UnquotedParamsFilePreProcessorTest.testNewlines
#[test]
fn test_newlines() {
    let file_system = new_file_system("unquoted");
    let params_file = file_system.get_path("paramsFile");
    write_lines(
        &file_system,
        "paramsFile",
        &["arg1\narg2\rarg3\r\narg4 arg5\targ6\n\rarg7\\ arg8"],
    );
    let params_file_pre_processor = UnquotedParamsFilePreProcessor::new(file_system);
    let args = pre_process(&params_file_pre_processor, &[&format!("@{params_file}")]).unwrap();
    assert_eq!(
        args,
        ["arg1", "arg2", "arg3", "arg4 arg5\targ6", "", "arg7\\ arg8"]
    );
}

/// A file that is not there: Java's `NoSuchFileException`, whose message is the path.
#[test]
fn missing_params_file_names_the_path() {
    let file_system = new_file_system("unquoted_missing");
    let params_file_pre_processor = UnquotedParamsFilePreProcessor::new(file_system);
    let e = pre_process(&params_file_pre_processor, &["@missing//file/"]).unwrap_err();
    assert_eq!(
        e.get_message(),
        "Error reading params file: missing/file missing/file"
    );
    assert_eq!(e.get_invalid_argument(), Some("@missing//file/"));
}

/// Malformed UTF-8: Java's `MalformedInputException`.
#[test]
fn malformed_utf8_is_input_length() {
    let file_system = new_file_system("unquoted_malformed");
    std::fs::write(file_system.get_path("p").as_path(), b"ok\n\xff\n").unwrap();
    let params_file_pre_processor = UnquotedParamsFilePreProcessor::new(file_system);
    let e = pre_process(&params_file_pre_processor, &["@p"]).unwrap_err();
    assert_eq!(
        e.get_message(),
        "Error reading params file: p Input length = 1"
    );
}
