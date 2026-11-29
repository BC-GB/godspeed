//! Word (.docx) and PowerPoint (.pptx) files to text. Both are zip archives of XML; the text is
//! pulled out with the same patterns the TypeScript uses (no layout, no images). Slides come in
//! presentation order, headed "--- Slide N ---" like PDF pages, with each slide's notes after it.

use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use gs_base::posix;
use gs_base::re::Re;
use gs_base::text::{from_utf8_lossy, trim};

use crate::entities::decode_entities;
use crate::ioerr::read_file_limited;
use crate::zipfile::{ZIP_LIMIT, Zip};

const NOT_OFFICE: &str = "This file can't be opened as a Word or PowerPoint file. Save it again as .docx, .pptx or PDF.";
const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 8192;
const MAX_XML_BYTES: usize = 4 * 1024 * 1024;
const MAX_TOTAL_XML_BYTES: usize = 32 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;
const MAX_TEXT_RUNS: usize = 65_536;
const MAX_SLIDES: usize = 2048;

struct OfficeParts {
	zip: Zip,
	remaining_bytes: usize,
}

impl OfficeParts {
	fn read_text(&mut self, name: &str) -> Result<Option<String>, String> {
		let limit = self.remaining_bytes.min(MAX_XML_BYTES);
		let Some(bytes) = self.zip.read_limited(name, limit)? else { return Ok(None) };
		self.remaining_bytes -= bytes.len();
		Ok(Some(from_utf8_lossy(&bytes)))
	}
}

static WORD_RUN: LazyLock<Re> = LazyLock::new(|| Re::new(r"<w:t(?:\s[^>]*)?>([^<]*)<\/w:t>|<w:tab\/>|<w:(?:br|cr)\b[^>]*>|<\/w:p>", "g"));
static SLIDE_RUN: LazyLock<Re> = LazyLock::new(|| Re::new(r"<a:t(?:\s[^>]*)?>([^<]*)<\/a:t>|<a:br\b[^>]*>|<\/a:p>", "g"));
static BLANK_BEFORE_BREAK: LazyLock<Re> = LazyLock::new(|| Re::new(r"[ \t]+\n", "g"));
static BLANK_LINES: LazyLock<Re> = LazyLock::new(|| Re::new(r"\n{3,}", "g"));
static RELATIONSHIP: LazyLock<Re> = LazyLock::new(|| Re::new(r"<Relationship\b[^>]*>", "g"));
static REL_ID: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bId="([^"]+)""#, ""));
static REL_TARGET: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bTarget="([^"]+)""#, ""));
static SLIDE_ID: LazyLock<Re> = LazyLock::new(|| Re::new(r#"<p:sldId\b[^>]*\br:id="([^"]+)""#, "g"));
static SLIDE_FILE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^ppt\/slides\/slide\d+\.xml$", ""));
static SLIDE_NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r"slide(\d+)\.xml$", ""));
static FIELD: LazyLock<Re> = LazyLock::new(|| Re::new(r"<a:fld\b[\s\S]*?<\/a:fld>", "g"));

/// The TypeScript looks entities up on a plain object, so names that live on `Object.prototype`
/// answer with that function's source text.
fn entity_text(name: &str) -> Option<&'static str> {
	Some(match name {
		"amp" => "&",
		"lt" => "<",
		"gt" => ">",
		"quot" => "\"",
		"apos" => "'",
		"__proto__" => "[object Object]",
		"constructor" => "function Object() { [native code] }",
		"__defineGetter__" => "function __defineGetter__() { [native code] }",
		"__defineSetter__" => "function __defineSetter__() { [native code] }",
		"hasOwnProperty" => "function hasOwnProperty() { [native code] }",
		"__lookupGetter__" => "function __lookupGetter__() { [native code] }",
		"__lookupSetter__" => "function __lookupSetter__() { [native code] }",
		"isPrototypeOf" => "function isPrototypeOf() { [native code] }",
		"propertyIsEnumerable" => "function propertyIsEnumerable() { [native code] }",
		"toString" => "function toString() { [native code] }",
		"valueOf" => "function valueOf() { [native code] }",
		"toLocaleString" => "function toLocaleString() { [native code] }",
		_ => return None,
	})
}

/// Text runs in reading order: breaks and tabs keep their spacing, paragraphs end a line.
fn xml_text(xml: &str, run: &Re) -> Result<String, String> {
	let matches = run.captures_up_to(xml, MAX_TEXT_RUNS + 1);
	if matches.len() > MAX_TEXT_RUNS {
		return Err(ZIP_LIMIT.to_owned());
	}
	let mut out = String::new();
	for m in matches {
		if let Some(text) = m.get(1) {
			out.push_str(&decode_entities(&text, entity_text));
		} else if m.as_string().contains("tab") {
			out.push('\t');
		} else {
			out.push('\n');
		}
		if out.len() > MAX_TEXT_BYTES {
			return Err(ZIP_LIMIT.to_owned());
		}
	}
	let out = BLANK_BEFORE_BREAK.replace(&out, "\n");
	Ok(trim(&BLANK_LINES.replace(&out, "\n\n")).to_owned())
}

fn docx_text(parts: &mut OfficeParts) -> Result<String, String> {
	let doc = parts.read_text("word/document.xml")?.ok_or(NOT_OFFICE)?;
	xml_text(&doc, &WORD_RUN)
}

/// Relationship targets by id, resolved against the part's folder (an id keeps its first place).
fn rel_targets(parts: &mut OfficeParts, part: &str) -> Result<Vec<(String, String)>, String> {
	let folder = posix::dirname(part);
	let rels = parts.read_text(&posix::join(&[&folder, "_rels", &format!("{}.rels", posix::basename(part))]))?;
	let matches = RELATIONSHIP.captures_up_to(&rels.unwrap_or_default(), MAX_ARCHIVE_ENTRIES + 1);
	if matches.len() > MAX_ARCHIVE_ENTRIES {
		return Err(ZIP_LIMIT.to_owned());
	}
	let mut out = Vec::new();
	let mut positions: HashMap<String, usize> = HashMap::new();
	for m in matches {
		let tag = m.as_string();
		let (Some(id), Some(target)) = (REL_ID.captures(&tag).and_then(|c| c.get(1)), REL_TARGET.captures(&tag).and_then(|c| c.get(1))) else { continue };
		let target = posix::normalize(&posix::join(&[&folder, &target]));
		match positions.get(&id) {
			Some(&position) => out[position] = (id, target),
			None => {
				positions.insert(id.clone(), out.len());
				out.push((id, target));
			}
		}
	}
	Ok(out)
}

/// `Number(...)` of the digits in a slide file's name, 0 when there are none.
fn slide_number(name: &str) -> f64 {
	SLIDE_NUMBER.captures(name).and_then(|c| c.get(1)).and_then(|n| n.parse().ok()).unwrap_or(0.0)
}

/// The slide parts in presentation order (file-number order when the presentation doesn't list them).
fn slide_parts(parts: &mut OfficeParts) -> Result<Vec<String>, String> {
	let presentation = parts.read_text("ppt/presentation.xml")?.unwrap_or_default();
	let matches = SLIDE_ID.captures_up_to(&presentation, MAX_SLIDES + 1);
	if matches.len() > MAX_SLIDES {
		return Err(ZIP_LIMIT.to_owned());
	}
	let targets: HashMap<_, _> = rel_targets(parts, "ppt/presentation.xml")?.into_iter().collect();
	let listed: Vec<String> = matches
		.into_iter()
		.filter_map(|m| {
			let id = m.get(1)?;
			targets.get(&id).cloned()
		})
		.filter(|target| !target.is_empty() && parts.zip.has(target))
		.collect();
	if !listed.is_empty() {
		return Ok(listed);
	}
	let mut files: Vec<&str> = parts.zip.names().filter(|name| SLIDE_FILE.test(name)).take(MAX_SLIDES + 1).collect();
	if files.len() > MAX_SLIDES {
		return Err(ZIP_LIMIT.to_owned());
	}
	files.sort_by(|a, b| slide_number(a).total_cmp(&slide_number(b)));
	Ok(files.into_iter().map(str::to_owned).collect())
}

fn pptx_text(parts: &mut OfficeParts) -> Result<String, String> {
	let slides = slide_parts(parts)?;
	if slides.is_empty() && !parts.zip.has("ppt/presentation.xml") {
		return Err(NOT_OFFICE.to_owned());
	}
	let mut text = String::new();
	for (i, part) in slides.iter().enumerate() {
		let body = xml_text(&parts.read_text(part)?.unwrap_or_default(), &SLIDE_RUN)?;
		let notes_part = rel_targets(parts, part)?.into_iter().map(|(_, target)| target).find(|target| target.contains("/notesSlides/"));
		let notes = match notes_part {
			// The notes page repeats the slide number as a field: leave it out.
			Some(notes_part) => xml_text(&FIELD.replace(&parts.read_text(&notes_part)?.unwrap_or_default(), ""), &SLIDE_RUN)?,
			None => String::new(),
		};
		let notes = if notes.is_empty() { notes } else { format!("Notes:\n{notes}") };
		let lines = [format!("--- Slide {} ---", i + 1), body, notes];
		let slide = lines.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
		if text.len() + slide.len() + if i == 0 { 0 } else { 2 } > MAX_TEXT_BYTES {
			return Err(ZIP_LIMIT.to_owned());
		}
		if i != 0 {
			text.push_str("\n\n");
		}
		text.push_str(&slide);
	}
	Ok(text)
}

/// A .docx or .pptx file's text. The error is a plain message for files that aren't really
/// Word/PowerPoint files or are password-protected.
pub fn office_text(file: &Path) -> Result<String, String> {
	let bytes = read_file_limited(file, MAX_ARCHIVE_BYTES, ZIP_LIMIT)?;
	let zip = Zip::open_limited(bytes, NOT_OFFICE, MAX_ARCHIVE_ENTRIES)?;
	let mut parts = OfficeParts { zip, remaining_bytes: MAX_TOTAL_XML_BYTES };
	let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
	if posix::extname(&name).to_lowercase() == ".pptx" {
		pptx_text(&mut parts)
	} else {
		docx_text(&mut parts)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_part_read_counts_toward_the_office_budget() {
		let golden = gs_json::parse(include_str!("../tests/golden/files.json")).unwrap();
		let office = golden.as_arr().unwrap().iter().find(|case| case["name"].as_str() == Some("office")).unwrap();
		let document = office["output"].as_arr().unwrap().iter().find(|case| {
			case["file"].str_or_empty().ends_with(".docx") && case.get("error").is_none()
		}).unwrap();
		let hex = document["hex"].str_or_empty();
		let bytes = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
		let zip = Zip::open(bytes, NOT_OFFICE).unwrap();
		let part = "word/document.xml";
		let size = zip.read(part).unwrap().unwrap().len();
		let mut parts = OfficeParts { zip, remaining_bytes: size };
		assert!(!docx_text(&mut parts).unwrap().is_empty());
		assert_eq!(parts.remaining_bytes, 0);
		assert_eq!(docx_text(&mut parts), Err(ZIP_LIMIT.to_owned()));
	}
}
