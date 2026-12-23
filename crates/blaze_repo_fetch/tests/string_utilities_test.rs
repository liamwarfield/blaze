//! The `bytesCountToDisplayString` case of `util/StringUtilitiesTest.java`. Blaze's port of
//! `StringUtilities.bytesCountToDisplayString` is in `downloader/download_progress_event.rs`.

use blaze_repo_fetch::downloader::download_progress_event::bytes_count_to_display_string;

// Java: src/test/java/com/google/devtools/build/lib/util/StringUtilitiesTest.java:78 StringUtilitiesTest.testBytesCountToDisplayString
#[test]
fn test_bytes_count_to_display_string() {
    assert_eq!(bytes_count_to_display_string(1000), "1000 B");
    assert_eq!(bytes_count_to_display_string(1 << 10), "1.0 KiB");
    assert_eq!(
        bytes_count_to_display_string((1 << 10) + (1 << 10) / 10),
        "1.1 KiB"
    );
    assert_eq!(bytes_count_to_display_string(1 << 20), "1.0 MiB");
    assert_eq!(
        bytes_count_to_display_string((1 << 20) + (1 << 20) / 10),
        "1.1 MiB"
    );
    assert_eq!(bytes_count_to_display_string(1 << 30), "1.0 GiB");
    assert_eq!(
        bytes_count_to_display_string((1 << 30) + (1 << 30) / 10),
        "1.1 GiB"
    );
    assert_eq!(bytes_count_to_display_string(1i64 << 40), "1.0 TiB");
    assert_eq!(
        bytes_count_to_display_string((1i64 << 40) + (1i64 << 40) / 10),
        "1.1 TiB"
    );
    assert_eq!(bytes_count_to_display_string(1i64 << 50), "1024.0 TiB");
}
