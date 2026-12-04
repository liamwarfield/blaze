//! Port of src/test/java/com/google/devtools/common/options/ParamsFilePreProcessorTest.java.
// Java: src/test/java/com/google/devtools/common/options/ParamsFilePreProcessorTest.java

mod params_support;

use blaze_options::params_file_pre_processor::{
    NioPath, ParamsFileParser, ParamsFilePreProcessor, error_message, too_many_args_error_message,
};
use params_support::{new_file_system, pre_process};

const PARAM_FILE_ARGS: [&str; 3] = ["params", "file", "args"];

struct MockParamsFilePreProcessor;

impl ParamsFileParser for MockParamsFilePreProcessor {
    fn parse(&self, _params_file: &NioPath) -> Result<Vec<String>, String> {
        Ok(PARAM_FILE_ARGS.iter().map(|s| s.to_string()).collect())
    }
}

/// `setup()`: `new MockParamsFilePreProcessor(Jimfs.newFileSystem())`.
fn params_file_pre_processor() -> ParamsFilePreProcessor<MockParamsFilePreProcessor> {
    ParamsFilePreProcessor::new(new_file_system("mock"), MockParamsFilePreProcessor)
}

// Java: ParamsFilePreProcessorTest.testNoArgs
#[test]
fn test_no_args() {
    let args = pre_process(&params_file_pre_processor(), &[]).unwrap();
    assert!(args.is_empty());
}

// Java: ParamsFilePreProcessorTest.testNoParamsFile
#[test]
fn test_no_params_file() {
    let raw_args = ["--foo", "foo val"];
    let args = pre_process(&params_file_pre_processor(), &raw_args).unwrap();
    assert_eq!(args, raw_args);
}

// Java: ParamsFilePreProcessorTest.testParamsFileNotFirst
#[test]
fn test_params_file_not_first() {
    let raw_args = ["--foo", "foo val", "@paramsFile"];
    let args = pre_process(&params_file_pre_processor(), &raw_args).unwrap();
    assert_eq!(args, raw_args);
}

// Java: ParamsFilePreProcessorTest.testTooManyArgs
#[test]
fn test_too_many_args() {
    let raw_args = ["@paramsFile", "--foo", "foo val"];
    let expected = pre_process(&params_file_pre_processor(), &raw_args).unwrap_err();
    let raw: Vec<String> = raw_args.iter().map(|s| s.to_string()).collect();
    assert_eq!(expected.get_message(), too_many_args_error_message(&raw));
    assert_eq!(
        expected.get_message(),
        "A params file must be the only argument: [@paramsFile, --foo, foo val]"
    );
}

struct ExceptionParser;

impl ParamsFileParser for ExceptionParser {
    fn parse(&self, params_file: &NioPath) -> Result<Vec<String>, String> {
        Err(format!("Error parsing {params_file}"))
    }
}

// Java: ParamsFilePreProcessorTest.testExceptionDuringParsing
#[test]
fn test_exception_during_parsing() {
    let file_system = new_file_system("exception");
    let params_file_name = "paramsFile";
    let params_file = file_system.get_path(params_file_name);
    let exception_parser = ParamsFilePreProcessor::new(file_system, ExceptionParser);
    let expected = pre_process(&exception_parser, &[&format!("@{params_file_name}")]).unwrap_err();
    assert_eq!(
        expected.get_message(),
        error_message(&params_file, &format!("Error parsing {params_file_name}"))
    );
    assert_eq!(
        expected.get_message(),
        "Error reading params file: paramsFile Error parsing paramsFile"
    );
}

// Java: ParamsFilePreProcessorTest.testParamsFile
#[test]
fn test_params_file() {
    let args = pre_process(&params_file_pre_processor(), &["@paramsFile"]).unwrap();
    assert_eq!(args, PARAM_FILE_ARGS);
}
