//! Tests for `RecordOutputStream`.
// Java: src/test/java/com/google/devtools/build/lib/util/io/RecordOutputStreamTest.java:26 RecordOutputStreamTest

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use blaze_exec::actions::cache::record_output_stream::RecordOutputStream;
use blaze_exec::exec::io::FlushingOutputStream;

/// `ByteArrayOutputStream`, shared so that the test reads what the stream wrote.
#[derive(Clone, Default)]
struct ByteArrayOutputStream(Arc<Mutex<Vec<u8>>>);

impl ByteArrayOutputStream {
    fn to_byte_array(&self) -> Vec<u8> {
        self.0.lock().unwrap().clone()
    }
}

impl Write for ByteArrayOutputStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// `new RecordOutputStream(baos)`.
fn record_output_stream(baos: &ByteArrayOutputStream) -> RecordOutputStream {
    RecordOutputStream::new(Box::new(FlushingOutputStream(baos.clone())))
}

/// `new byte[65536]` holding `(byte) i` at each index.
fn large_record() -> Vec<u8> {
    (0..65536).map(|i| i as u8).collect()
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/RecordOutputStreamTest.java:28 RecordOutputStreamTest.empty
#[test]
fn empty() {
    let baos = ByteArrayOutputStream::default();
    let mut record_out = record_output_stream(&baos);
    record_out.close().unwrap();
    assert!(baos.to_byte_array().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/RecordOutputStreamTest.java:35 RecordOutputStreamTest.write_singleRecord
#[test]
fn write_single_record() {
    let baos = ByteArrayOutputStream::default();
    let mut record_out = record_output_stream(&baos);
    record_out.write_bytes(&[0x12, 0x34, 0x56]).unwrap();
    record_out.finish_record();
    record_out.close().unwrap();
    assert_eq!(baos.to_byte_array(), vec![0x12, 0x34, 0x56]);
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/RecordOutputStreamTest.java:45 RecordOutputStreamTest.write_multipleRecords
#[test]
fn write_multiple_records() {
    let baos = ByteArrayOutputStream::default();
    let mut record_out = record_output_stream(&baos);
    record_out.write_bytes(&[0x12, 0x34, 0x56]).unwrap();
    record_out.finish_record();
    record_out.write_bytes(&[0x21, 0x43, 0x65]).unwrap();
    record_out.finish_record();
    record_out.close().unwrap();
    assert_eq!(
        baos.to_byte_array(),
        vec![0x12, 0x34, 0x56, 0x21, 0x43, 0x65]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/RecordOutputStreamTest.java:57 RecordOutputStreamTest.write_largeRecord_singleWrite
#[test]
fn write_large_record_single_write() {
    let record = large_record();
    let baos = ByteArrayOutputStream::default();
    let mut record_out = record_output_stream(&baos);
    record_out.write_bytes(&record).unwrap();
    record_out.finish_record();
    record_out.close().unwrap();
    assert_eq!(baos.to_byte_array(), record);
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/RecordOutputStreamTest.java:71 RecordOutputStreamTest.write_largeRecord_multipleWrites
#[test]
fn write_large_record_multiple_writes() {
    let record = large_record();
    let baos = ByteArrayOutputStream::default();
    let mut record_out = record_output_stream(&baos);
    for b in &record {
        // `write(int b)`: one byte.
        record_out.write_bytes(std::slice::from_ref(b)).unwrap();
    }
    record_out.finish_record();
    record_out.close().unwrap();
    assert_eq!(baos.to_byte_array(), record);
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/RecordOutputStreamTest.java:87 RecordOutputStreamTest.flush_onlyCompleteRecords
#[test]
fn flush_only_complete_records() {
    let baos = ByteArrayOutputStream::default();
    let mut record_out = record_output_stream(&baos);
    record_out.write_bytes(&[0x12, 0x34]).unwrap();
    record_out.finish_record();
    record_out.write_bytes(&[0x56, 0x78]).unwrap();
    record_out.flush_records().unwrap();
    assert_eq!(baos.to_byte_array(), vec![0x12, 0x34]);
    record_out.write_bytes(&[0x21, 0x43]).unwrap();
    record_out.finish_record();
    record_out.flush_records().unwrap();
    assert_eq!(
        baos.to_byte_array(),
        vec![0x12, 0x34, 0x56, 0x78, 0x21, 0x43]
    );
    record_out.close().unwrap();
}

// Java: src/test/java/com/google/devtools/build/lib/util/io/RecordOutputStreamTest.java:103 RecordOutputStreamTest.close_onlyCompleteRecords
#[test]
fn close_only_complete_records() {
    let baos = ByteArrayOutputStream::default();
    let mut record_out = record_output_stream(&baos);
    record_out.write_bytes(&[0x21, 0x34]).unwrap();
    record_out.finish_record();
    record_out.write_bytes(&[0x56, 0x78]).unwrap();
    record_out.close().unwrap();
    assert_eq!(baos.to_byte_array(), vec![0x21, 0x34]);
}
