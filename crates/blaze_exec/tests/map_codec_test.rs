//! Tests for `MapCodec`.
// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:34 MapCodecTest

use std::io::{Read, Write};
use std::sync::Arc;

use blaze_exec::actions::cache::map_codec::{
    DataInput, DataOutput, MapCodec, MapCodecEntry, create_reader, create_writer,
};
use blaze_vfs::{DigestHashFunction, FileSystemExt, InMemoryFileSystem, Path};

/// The fixture: `testPath` on a fresh `InMemoryFileSystem`.
fn test_path() -> Path {
    let fs: blaze_vfs::FileSystemRef =
        Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    fs.get_path("/test")
}

/// `TEST_CODEC`: keys and values are ints.
struct TestCodec;

impl MapCodec<i32, i32> for TestCodec {
    fn read_key(&self, in_: &mut DataInput) -> std::io::Result<i32> {
        in_.read_int()
    }
    fn read_value(&self, in_: &mut DataInput) -> std::io::Result<i32> {
        in_.read_int()
    }
    fn write_key(&self, key: &i32, out: &mut DataOutput<'_>) -> std::io::Result<()> {
        out.write_int(*key)
    }
    fn write_value(&self, value: &i32, out: &mut DataOutput<'_>) -> std::io::Result<()> {
        out.write_int(*value)
    }
}

static TEST_CODEC: TestCodec = TestCodec;

fn codec() -> &'static dyn MapCodec<i32, i32> {
    &TEST_CODEC
}

/// Java's int literal `0x87654321` (negative as an int).
const X87654321: i32 = 0x87654321_u32 as i32;

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:63 MapCodecTest.createWriter_overwriteMissingFileWithEmpty
#[test]
fn create_writer_overwrite_missing_file_with_empty() {
    let test_path = test_path();
    let out = create_writer(codec(), &test_path, 0x42, /* overwrite= */ true).unwrap();
    out.close().unwrap();

    assert_byte_contents(&test_path, "00000000 20071105 00000000 00000042");
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:70 MapCodecTest.createWriter_overwriteMissingFileWithNonEmpty
#[test]
fn create_writer_overwrite_missing_file_with_non_empty() {
    let test_path = test_path();
    let mut out = create_writer(codec(), &test_path, 0x42, /* overwrite= */ true).unwrap();
    out.write_entry(&0x12345678, Some(&X87654321)).unwrap();
    out.write_entry(&0xabcdef, None).unwrap();
    out.close().unwrap();

    assert_byte_contents(
        &test_path,
        "00000000 20071105 00000000 00000042 fe 12345678 01 87654321 fe 00abcdef 00",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:81 MapCodecTest.createWriter_overwriteExistingFile
#[test]
fn create_writer_overwrite_existing_file() {
    let test_path = test_path();
    write_byte_contents(
        &test_path,
        "00000000 20071105 00000000 00000042 fe 12345678 01 87654321",
    );

    let mut out = create_writer(codec(), &test_path, 0x42, /* overwrite= */ true).unwrap();
    out.write_entry(&X87654321, Some(&0x12345678)).unwrap();
    out.close().unwrap();

    assert_byte_contents(
        &test_path,
        "00000000 20071105 00000000 00000042 fe 87654321 01 12345678",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:92 MapCodecTest.writer_appendToMissingFile
#[test]
fn writer_append_to_missing_file() {
    let test_path = test_path();
    let mut out = create_writer(codec(), &test_path, 0x42, /* overwrite= */ false).unwrap();
    out.write_entry(&0x12345678, Some(&X87654321)).unwrap();
    out.close().unwrap();

    assert_byte_contents(
        &test_path,
        "00000000 20071105 00000000 00000042 fe 12345678 01 87654321",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:101 MapCodecTest.writer_appendToExistingEmptyFile
#[test]
fn writer_append_to_existing_empty_file() {
    let test_path = test_path();
    write_byte_contents(&test_path, "00000000 20071105 00000000 00000042");

    let mut out = create_writer(codec(), &test_path, 0x42, /* overwrite= */ false).unwrap();
    out.write_entry(&X87654321, Some(&0x12345678)).unwrap();
    out.close().unwrap();

    assert_byte_contents(
        &test_path,
        "00000000 20071105 00000000 00000042 fe 87654321 01 12345678",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:112 MapCodecTest.writer_appendToExistingNonEmptyFile
#[test]
fn writer_append_to_existing_non_empty_file() {
    let test_path = test_path();
    write_byte_contents(
        &test_path,
        "00000000 20071105 00000000 00000042 fe 12345678 01 87654321",
    );

    let mut out = create_writer(codec(), &test_path, 0x42, /* overwrite= */ false).unwrap();
    out.write_entry(&X87654321, Some(&0x12345678)).unwrap();
    out.close().unwrap();

    assert_byte_contents(
        &test_path,
        "00000000 20071105 00000000 00000042 fe 12345678 01 87654321 fe 87654321 01 12345678",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:125 MapCodecTest.createReader_emptyFile
#[test]
fn create_reader_empty_file() {
    let test_path = test_path();
    write_byte_contents(&test_path, "00000000 20071105 00000000 00000042");

    let mut in_ = create_reader(codec(), &test_path, 0x42).unwrap();
    assert_eq!(in_.read_entry().unwrap(), None);
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:134 MapCodecTest.createReader_nonEmptyFile
#[test]
fn create_reader_non_empty_file() {
    let test_path = test_path();
    write_byte_contents(
        &test_path,
        "00000000 20071105 00000000 00000042 fe 12345678 01 87654321 fe 00abcdef 00",
    );

    let mut in_ = create_reader(codec(), &test_path, 0x42).unwrap();
    assert_eq!(
        in_.read_entry().unwrap(),
        Some(MapCodecEntry {
            key: 0x12345678,
            value: Some(X87654321),
        })
    );
    assert_eq!(
        in_.read_entry().unwrap(),
        Some(MapCodecEntry {
            key: 0xabcdef,
            value: None,
        })
    );
    assert_eq!(in_.read_entry().unwrap(), None);
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:146 MapCodecTest.createReader_missingFile
#[test]
fn create_reader_missing_file() {
    let test_path = test_path();
    let e = create_reader(codec(), &test_path, 0x42).err().unwrap();
    assert!(e.to_string().contains("No such file or directory"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:152 MapCodecTest.createReader_badMagic
#[test]
fn create_reader_bad_magic() {
    let test_path = test_path();
    write_byte_contents(&test_path, "00000000 12345678 00000000 00000042");

    let e = create_reader(codec(), &test_path, 0x42).err().unwrap();
    assert!(e.to_string().contains("Bad magic number"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:160 MapCodecTest.createReader_incompatibleVersion
#[test]
fn create_reader_incompatible_version() {
    let test_path = test_path();
    write_byte_contents(&test_path, "00000000 20071105 00000000 00000042");

    let e = create_reader(codec(), &test_path, 0x43).err().unwrap();
    assert!(e.to_string().contains("Incompatible version"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/util/MapCodecTest.java:168 MapCodecTest.createReader_corruptedEntry
#[test]
fn create_reader_corrupted_entry() {
    let test_path = test_path();
    write_byte_contents(
        &test_path,
        "00000000 20071105 00000000 00000042 fe 12345678 01 87654321 ff 11111111 01 22222222",
    );

    let mut in_ = create_reader(codec(), &test_path, 0x42).unwrap();
    assert_eq!(
        in_.read_entry().unwrap(),
        Some(MapCodecEntry {
            key: 0x12345678,
            value: Some(X87654321),
        })
    );
    let e = in_.read_entry().unwrap_err();
    assert!(e.to_string().contains("Corrupted entry"), "{e}");
}

/// `writeByteContents(path, hex)`: `FileSystemUtils.writeContent` of the decoded bytes.
fn write_byte_contents(path: &Path, hex: &str) {
    let content = hex::decode(hex.replace(' ', "")).unwrap();
    let mut out = path.get_output_stream().unwrap();
    out.write_all(&content).unwrap();
    out.flush().unwrap();
}

/// `assertByteContents(path, hex)`: the file's bytes in lower-case base16.
fn assert_byte_contents(path: &Path, hex: &str) {
    let mut content = Vec::new();
    path.get_input_stream()
        .unwrap()
        .read_to_end(&mut content)
        .unwrap();
    let actual = hex::encode(content);
    let expected = hex.replace(' ', "");
    assert_eq!(actual, expected);
}
