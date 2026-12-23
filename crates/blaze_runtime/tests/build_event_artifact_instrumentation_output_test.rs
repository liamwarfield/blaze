//! Port of `BuildEventArtifactInstrumentationOutputTest`.
// Java: src/test/java/com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutputTest.java:37 BuildEventArtifactInstrumentationOutputTest

use std::collections::HashMap;
use std::sync::Arc;

use blaze_bep::buildeventstream::{
    BuildEvent, BuildEventArtifactUploader, LocalFile, LocalFileType, PathConverterFuture,
    UploadContext,
};
use blaze_buildtool::buildtool::build_result::BuildToolLogCollection;
use blaze_runtime::profiler_init::BuildEventArtifactInstrumentationOutputBuilder;
use blaze_vfs::Path;

/// `mock(BuildEventArtifactUploader.class)`, with `startUpload(LocalFileType.LOG, null)`
/// returning `upload` when one is given.
// PORT: a hand-written uploader in place of the Mockito mock; the methods these tests do not
// reach are unreachable.
struct FakeUploader {
    upload: Option<fn() -> UploadContext>,
}

impl BuildEventArtifactUploader for FakeUploader {
    fn upload(&self, _files: HashMap<Path, LocalFile>) -> PathConverterFuture {
        unreachable!("the instrumentation output does not upload files")
    }

    fn may_be_slow(&self) -> bool {
        unreachable!("the instrumentation output does not ask")
    }

    fn start_upload(
        &self,
        file_type: LocalFileType,
        input_supplier: Option<Box<dyn Fn() -> std::io::Result<Box<dyn std::io::Read>> + Send>>,
    ) -> UploadContext {
        // when(...startUpload(LocalFileType.LOG, null)): the stubbed arguments.
        assert_eq!(file_type, LocalFileType::Log);
        assert!(input_supplier.is_none());
        (self
            .upload
            .expect("startUpload is not stubbed in this test"))()
    }

    fn retain(&self) {
        unreachable!("the instrumentation output does not retain the uploader")
    }

    fn release(&self) {
        unreachable!("the instrumentation output does not release the uploader")
    }
}

fn mock_uploader() -> Arc<dyn BuildEventArtifactUploader> {
    Arc::new(FakeUploader { upload: None })
}

/// The message of the panic `f` raises (`assertThrows(NullPointerException.class, ...)`).
fn panic_message(f: impl FnOnce() + std::panic::UnwindSafe) -> String {
    let payload = std::panic::catch_unwind(f).expect_err("expected a panic");
    if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else {
        panic!("a panic without a message")
    }
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutputTest.java:41 BuildEventArtifactInstrumentationOutputTest.setup
fn bep_instrumentation_output_builder() -> BuildEventArtifactInstrumentationOutputBuilder {
    BuildEventArtifactInstrumentationOutputBuilder::new()
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutputTest.java:46 BuildEventArtifactInstrumentationOutputTest.testBepInstrumentationBuilder_failToBuildWhenMissingName
#[test]
fn test_bep_instrumentation_builder_fail_to_build_when_missing_name() {
    let builder = bep_instrumentation_output_builder().set_uploader(mock_uploader());
    let message = panic_message(std::panic::AssertUnwindSafe(move || {
        builder.build();
    }));
    assert_eq!(
        message,
        "NullPointerException: Cannot create BuildEventArtifactInstrumentationOutput without name"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutputTest.java:58 BuildEventArtifactInstrumentationOutputTest.testBepInstrumentationBuilder_failToBuildWhenMissingBepUploader
#[test]
fn test_bep_instrumentation_builder_fail_to_build_when_missing_bep_uploader() {
    let builder = bep_instrumentation_output_builder().set_name("bep");
    let message = panic_message(std::panic::AssertUnwindSafe(move || {
        builder.build();
    }));
    assert_eq!(
        message,
        "NullPointerException: Cannot create BuildEventArtifactInstrumentationOutput without \
         bepUploader"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutputTest.java:68 BuildEventArtifactInstrumentationOutputTest.testBepInstrumentation_cannotPublishIfUploadNeverStarts
#[test]
fn test_bep_instrumentation_cannot_publish_if_upload_never_starts() {
    let bep_instrumentation_output = bep_instrumentation_output_builder()
        .set_name("bep")
        .set_uploader(mock_uploader())
        .build();

    let message = panic_message(std::panic::AssertUnwindSafe(|| {
        let mut build_tool_log_collection = BuildToolLogCollection::new();
        bep_instrumentation_output.publish(&mut build_tool_log_collection);
    }));
    assert!(message.starts_with("NullPointerException"), "{message}");
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/BuildEventArtifactInstrumentationOutputTest.java:83 BuildEventArtifactInstrumentationOutputTest.testBepInstrumentation_publishNameAndUriFuture
#[test]
fn test_bep_instrumentation_publish_name_and_uri_future() {
    // An UploadContext with a ByteArrayOutputStream and immediateFuture("uri/abc12345").
    fn fake_upload_load_context() -> UploadContext {
        UploadContext {
            output_stream: Box::new(Vec::<u8>::new()),
            uri: Ok("uri/abc12345".to_owned()),
        }
    }
    let fake_build_event_artifact_uploader: Arc<dyn BuildEventArtifactUploader> =
        Arc::new(FakeUploader {
            upload: Some(fake_upload_load_context),
        });

    let bep_instrumentation_output = bep_instrumentation_output_builder()
        .set_name("bep")
        .set_uploader(fake_build_event_artifact_uploader)
        .build();
    // Create the OutputStream will enforce fakeBuildEventArtifactUploader to create the
    // uploadContext.
    let _unused = bep_instrumentation_output.create_output_stream().unwrap();
    // isInstanceOf(BuildEventArtifactInstrumentationOutput.class): the builder's type.

    let mut build_tool_log_collection = BuildToolLogCollection::new();
    bep_instrumentation_output.publish(&mut build_tool_log_collection);
    build_tool_log_collection.freeze();

    let remote_uploads = build_tool_log_collection.to_event().remote_uploads();
    assert_eq!(remote_uploads.len(), 1);
    assert_eq!(remote_uploads[0].as_deref(), Some("uri/abc12345"));
}
