//! Shared fixture of the params-file pre-processor tests: Java's `Jimfs.newFileSystem()` is a
//! fresh directory under Cargo's test temp dir, used as the file system's working directory.

#![allow(dead_code)]

use std::sync::atomic::{AtomicUsize, Ordering};

use blaze_options::ArgAndFallbackData;
use blaze_options::OptionsParsingException;
use blaze_options::params_file_pre_processor::NioFileSystem;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// `Jimfs.newFileSystem()`: a file system with an empty working directory of its own.
pub fn new_file_system(name: &str) -> NioFileSystem {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "params_file_tests_{}_{}_{}",
        std::process::id(),
        name,
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    NioFileSystem::with_working_directory(dir)
}

/// `Files.write(path, lines, UTF_8, CREATE)`: each line followed by the line separator.
pub fn write_lines(fs: &NioFileSystem, path: &str, lines: &[&str]) {
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(fs.get_path(path).as_path(), text).unwrap();
}

/// The test classes' `preProcess(preProcessor, args)`.
pub fn pre_process(
    pre_processor: &dyn blaze_options::ArgsPreProcessor,
    args: &[&str],
) -> Result<Vec<String>, OptionsParsingException> {
    Ok(pre_processor
        .pre_process(ArgAndFallbackData::wrap_with_fallback_data(
            args.iter().copied(),
            None,
        ))?
        .into_iter()
        .map(|a| a.arg)
        .collect())
}
