//! Space files to text: office documents, EPUB books, captions, text sniffing, linked folder walks and fingerprints. The zip reader is also how a plugin zip is unpacked.

/// The most bytes admitted for one source file.
pub const MAX_SOURCE_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// The refusal shared by disk reads and linked snapshots.
pub const SOURCE_FILE_LIMIT: &str = "This file is too large to read. Choose a file of 64 MiB or less.";

/// The most UTF-8 bytes retained for one source.
pub const MAX_EXTRACTED_TEXT_BYTES: usize = 8 * 1024 * 1024;
const EXTRACTED_TEXT_LIMIT: &str = "This file contains too much text to read. Choose a file with 8 MiB of text or less.";
const MAX_DOCUMENT_ENTRIES: usize = 8192;

mod entities;
mod epub;
pub mod fingerprint;
mod inflate;
mod ioerr;
pub mod office;
pub mod text;
pub mod walk;
pub mod zipfile;
