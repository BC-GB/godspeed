//! PDF reading through Pdfium in bounded one-job worker processes: text, shape, search, extracts
//! and page images. Direct crate tests use one dedicated thread instead.
//!
//! Every call is a method on [`Pdf`] (`app.pdf`), named after the TypeScript function it replaces:
//! `text`, `pdf_extract`, `pdf_probe`, `pdf_shape`, `pdf_info`, `pdf_search`, `render_pdf_pages`.
//! `ops::parse_page_spec` and `ops::parse_int` are the free functions.

mod info;
mod open;
mod wire;

pub mod ops;
pub mod piece;
pub mod recolor;
pub mod render;
#[cfg(feature = "test-support")]
pub mod test_support;
pub mod text;
pub mod worker;

pub use info::{PdfInfo, may_hold_broken_formulas};
pub use ops::{PdfSearchHit, PdfShape};
pub use piece::{Found, Piece};
pub use render::{PageCrop, RenderedPdfPage};
pub use open::{MAX_PDF_BYTES, TOO_LARGE};
pub use worker::{BUSY, Pdf};
