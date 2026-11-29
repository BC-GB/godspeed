use std::collections::BTreeSet;
use std::path::Path;

use gs_base::re::{self, Re};
use gs_base::regexp::new_regexp;
use gs_base::text::{trim, trim_start};
use gs_json::{Json, json};
use pdfium_render::prelude::Pdfium;

use crate::open::{open, page, page_count, page_size};
use crate::text::{add_text, page_text};
use crate::worker::Pdf;
use crate::wire;

const MAX_SEARCH_HITS: usize = 1000;
const TOO_MANY_HITS: &str = "The PDF search has too many matches.";

/// Page count and the first page's width over height.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfShape {
	pub page_count: u32,
	pub aspect: f64,
}

/// One matching line: the page, the line (both from 1) and the lines around it.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfSearchHit {
	pub page: u32,
	pub line: u32,
	/// The hit line marked with `>>>` among its neighbours.
	pub context: String,
}

impl PdfSearchHit {
	/// The hit as the pdf_search tool returns it.
	pub fn to_json(&self) -> Json {
		json!({ "page": self.page, "line": self.line, "context": self.context })
	}
}

/// `parseInt(text, 10)`: the leading whole number, NaN when there is none.
pub fn parse_int(text: &str) -> f64 {
	let text = trim_start(text);
	let (sign, digits) = match text.as_bytes().first() {
		Some(b'-') => (-1.0, &text[1..]),
		Some(b'+') => (1.0, &text[1..]),
		_ => (1.0, text),
	};
	let end = digits.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(digits.len());
	if end == 0 {
		return f64::NAN;
	}
	sign * digits[..end].parse::<f64>().unwrap_or(f64::NAN)
}

/// `Math.max(low, x)`: NaN stays NaN (Rust's `max` would skip it).
fn clamp_low(x: f64, low: f64) -> f64 {
	if x.is_nan() { x } else { x.max(low) }
}

/// `Math.min(high, x)`.
fn clamp_high(x: f64, high: f64) -> f64 {
	if x.is_nan() { x } else { x.min(high) }
}

/// Parse `all` | `1-5` | `1,3,7` | `3` into a sorted 1-indexed page list.
pub fn parse_page_spec(spec: &str, total: u32) -> Vec<u32> {
	if trim(spec).to_lowercase() == "all" {
		return (1..=total).collect();
	}
	let last = f64::from(total);
	let mut pages = BTreeSet::new();
	for part in spec.split(',') {
		let part = trim(part);
		if part.is_empty() {
			continue;
		}
		if part.contains('-') {
			let mut halves = part.split('-');
			let mut number = clamp_low(parse_int(halves.next().unwrap_or("")), 1.0);
			let end = clamp_high(parse_int(halves.next().unwrap_or("")), last);
			// A NaN bound makes the loop test false, so nothing is added.
			while number <= end {
				pages.insert(number as u32);
				number += 1.0;
			}
		} else {
			let number = parse_int(part);
			if number >= 1.0 && number <= last {
				pages.insert(number as u32);
			}
		}
	}
	pages.into_iter().collect()
}

impl Pdf {
	/// Cheap validity check: opens the file and nothing else. Garbage files give pdf.js's error.
	pub async fn pdf_probe(&self, file: &Path) -> Result<(), String> {
		if self.is_isolated() {
			self.run_isolated(file, json!({ "operation": "probe" }), None).await?;
			return Ok(());
		}
		let file = file.to_owned();
		self.run_local(move |pdfium| probe(pdfium, &file)).await
	}

	/// Page count and the first page's width over height.
	pub async fn pdf_shape(&self, file: &Path) -> Result<PdfShape, String> {
		if self.is_isolated() {
			return wire::shape(self.run_isolated(file, json!({ "operation": "shape" }), None).await?);
		}
		let file = file.to_owned();
		self.run_local(move |pdfium| shape(pdfium, &file)).await
	}

	/// Every page's `(width, height)` in points, as pdf.js's viewport at scale 1 gives them
	/// (cheat-sheet-pdf.ts reads them to check a sheet).
	pub async fn pdf_page_sizes(&self, file: &Path) -> Result<Vec<(f64, f64)>, String> {
		if self.is_isolated() {
			return wire::page_sizes(self.run_isolated(file, json!({ "operation": "page_sizes" }), None).await?);
		}
		let file = file.to_owned();
		self.run_local(move |pdfium| page_sizes(pdfium, &file)).await
	}

	/// Find `query` (a regex, or plain text when `literal`) on every page, ignoring case, with
	/// `context_lines` (default 3) lines around each hit.
	pub async fn pdf_search(&self, file: &Path, query: &str, context_lines: Option<f64>, literal: bool) -> Result<Vec<PdfSearchHit>, String> {
		let context = context_lines.unwrap_or(3.0);
		if self.is_isolated() {
			let request = json!({ "operation": "search", "query": query, "context": wire::encode_number(context), "literal": literal });
			return wire::search_hits(self.run_isolated(file, request, None).await?);
		}
		let pattern = if literal {
			Re::new(&re::escape(query), "i")
		} else {
			new_regexp(query, "i").map_err(|message| format!("Invalid regex: {message}"))?
		};
		let file = file.to_owned();
		self.run_local(move |pdfium| search(pdfium, &file, pattern, context)).await
	}
}

pub(crate) fn probe(pdfium: &Pdfium, file: &Path) -> Result<(), String> {
	open(pdfium, file).map(|_| ())
}

pub(crate) fn shape(pdfium: &Pdfium, file: &Path) -> Result<PdfShape, String> {
	let doc = open(pdfium, file)?;
	let first = page(&doc, 1)?;
	let (width, height) = page_size(&first);
	Ok(PdfShape { page_count: page_count(&doc), aspect: width / height })
}

pub(crate) fn page_sizes(pdfium: &Pdfium, file: &Path) -> Result<Vec<(f64, f64)>, String> {
	let doc = open(pdfium, file)?;
	(1..=page_count(&doc)).map(|number| Ok(page_size(&page(&doc, number)?))).collect()
}

pub(crate) fn search(pdfium: &Pdfium, file: &Path, pattern: Re, context: f64) -> Result<Vec<PdfSearchHit>, String> {
	let doc = open(pdfium, file)?;
	let mut hits = Vec::new();
	let (mut total_text, mut total_output) = (0, 0);
	for number in 1..=page_count(&doc) {
		let text = page_text(&page(&doc, number)?)?;
		add_text(&mut total_text, &text)?;
		let lines: Vec<&str> = text.split('\n').collect();
		for (at, line) in lines.iter().enumerate() {
			if pattern.test(line) {
				if hits.len() >= MAX_SEARCH_HITS {
					return Err(TOO_MANY_HITS.to_owned());
				}
				let context = context_around(&lines, at, context);
				add_text(&mut total_output, &context)?;
				hits.push(PdfSearchHit { page: number, line: at as u32 + 1, context });
			}
		}
	}
	Ok(hits)
}

/// The lines from `context` before `at` to `context` after it, `slice` rules and all.
fn context_around(lines: &[&str], at: usize, context: f64) -> String {
	let start = clamp_low(at as f64 - context, 0.0);
	let end = clamp_high(at as f64 + context + 1.0, lines.len() as f64);
	let (from, to) = (slice_index(start, lines.len()), slice_index(end, lines.len()));
	let kept = if from < to { &lines[from..to] } else { &[][..] };
	kept.iter()
		.enumerate()
		.map(|(offset, line)| format!("{} {line}", if start + offset as f64 == at as f64 { ">>>" } else { "   " }))
		.collect::<Vec<_>>()
		.join("\n")
}

/// An `Array.prototype.slice` bound: whole part (NaN is 0), negative counts from the end, clamped.
fn slice_index(bound: f64, len: usize) -> usize {
	let bound = if bound.is_nan() { 0.0 } else { bound.trunc() };
	if bound < 0.0 { (len as f64 + bound).max(0.0) as usize } else { bound.min(len as f64) as usize }
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn parse_int_reads_the_leading_number() {
		assert_eq!(parse_int(" 12abc"), 12.0);
		assert_eq!(parse_int("+3"), 3.0);
		assert_eq!(parse_int("-3"), -3.0);
		assert_eq!(parse_int("1.5"), 1.0);
		assert!(parse_int("").is_nan());
		assert!(parse_int("x1").is_nan());
		assert!(parse_int("-").is_nan());
		assert_eq!(parse_int(&"9".repeat(400)), f64::INFINITY);
	}

	#[test]
	fn page_spec_basics() {
		assert_eq!(parse_page_spec("all", 3), [1, 2, 3]);
		assert_eq!(parse_page_spec("1-5", 3), [1, 2, 3]);
		assert_eq!(parse_page_spec("1,3,7", 3), [1, 3]);
		assert_eq!(parse_page_spec(" 2 , 1 ", 3), [1, 2]);
		assert!(parse_page_spec("-2", 3).is_empty());
		assert!(parse_page_spec("1-", 3).is_empty());
	}

	#[test]
	fn context_marks_the_hit_and_clips_at_the_edges() {
		let lines = ["a", "b", "c", "d"];
		assert_eq!(context_around(&lines, 0, 1.0), ">>> a\n    b");
		assert_eq!(context_around(&lines, 3, 1.0), "    c\n>>> d");
		assert_eq!(context_around(&lines, 1, 0.0), ">>> b");
		assert_eq!(context_around(&lines, 1, -3.0), "");
		assert_eq!(context_around(&lines, 1, f64::NAN), "");
		assert_eq!(context_around(&lines, 1, 1.5), "    a\n>>> b\n    c");
		assert_eq!(context_around(&lines, 2, 1.5), "    a\n    b\n    c\n    d");
	}
}
