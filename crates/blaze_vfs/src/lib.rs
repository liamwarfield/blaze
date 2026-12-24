//! Port of Bazel's `com.google.devtools.build.lib.vfs` (the parts later crates need).
//!
//! - [`PathFragment`]: normalized absolute or relative paths, pure string operations.
//! - [`os_path_policy`]: the Unix path policy, and the Windows policy for paths of a Windows
//!   execution platform. Code that runs only on a Windows host is skipped (PORTING.md, Windows-only
//!   paths).
//! - [`Root`], [`RootedPath`]: package-path roots and paths relative to them.
//! - [`FileSystem`] (trait), [`Path`], and [`UnixFileSystem`], the real file system via `std`.
//!
//! - [`InMemoryFileSystem`]: the file system Bazel's tests build their trees on.
//!
//! Not ported: serialization codecs, interning, globbing.

mod delete_trees_below;
pub mod detailed_io_exception;
pub mod digest_hash_function;
pub mod dirent;
pub mod file_status;
pub mod file_system;
pub mod file_system_utils;
pub mod in_memory_fs;
pub mod java_exception_class;
pub mod modified_file_set;
pub mod os_path_policy;
pub mod path;
pub mod path_fragment;
pub mod path_transforming_delegate_file_system;
pub mod root;
pub mod rooted_path;
pub mod stream_open;
pub mod symlinks;
pub mod syscall_cache;
pub mod testing;
pub mod unix_file_system;

pub use detailed_io_exception::DetailedIOException;
pub use digest_hash_function::{DigestHashFunction, DigestHasher};
pub use dirent::{Dirent, DirentType};
pub use file_status::{FileStatus, StatMetadata};
pub use file_system::{
    FileSymlinkLoopException, FileSystem, FileSystemExt, FileSystemRef, FlushOnCloseOutputStream,
    MAX_SYMLINKS, NotASymlinkException, OutputStream, SeekableByteChannel,
};
pub use in_memory_fs::InMemoryFileSystem;
pub use modified_file_set::ModifiedFileSet;
pub use path::{NOW_SENTINEL_TIME, Path};
pub use path_fragment::{InvalidBaseNameException, PathFragment, PathSegmentIterator};
pub use root::Root;
pub use rooted_path::RootedPath;
pub use stream_open::{
    StreamOpenFileNotFoundException, open_file_input_stream, open_file_output_stream,
};
pub use symlinks::Symlinks;
pub use unix_file_system::{NioFileSystemException, UnixFileSystem};
