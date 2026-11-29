//! Values passed between the server and its one-job PDF worker process.

use gs_json::{Json, json};

use crate::info::{PdfInfo, PdfPageInfo};
use crate::ops::{PdfSearchHit, PdfShape};
use crate::piece::{Found, Piece, PieceLabel, PiecePart};
use crate::render::{PageCrop, RenderedPdfPage};
use crate::text::QuoteBox;

const BAD_RESPONSE: &str = "The PDF reader returned an invalid response";

pub(crate) struct Output {
	pub value: Json,
	pub binaries: Vec<Vec<u8>>,
}

impl Output {
	pub fn value(value: Json) -> Output {
		Output { value, binaries: Vec::new() }
	}
}

fn bad() -> String {
	BAD_RESPONSE.to_owned()
}

pub(crate) fn encode_number(value: f64) -> Json {
	if value.is_finite() { Json::from(value) } else { Json::from(value.to_string()) }
}

pub(crate) fn decode_number(value: &Json) -> Option<f64> {
	value.as_f64().or_else(|| match value.as_str()? {
		"NaN" => Some(f64::NAN),
		"inf" => Some(f64::INFINITY),
		"-inf" => Some(f64::NEG_INFINITY),
		_ => None,
	})
}

fn f64_at(value: &Json, key: &str) -> Result<f64, String> {
	decode_number(&value[key]).ok_or_else(bad)
}

fn u32_at(value: &Json, key: &str) -> Result<u32, String> {
	let number = value[key].as_f64().filter(|number| number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(number)).ok_or_else(bad)?;
	Ok(number as u32)
}

fn usize_at(value: &Json, key: &str) -> Result<usize, String> {
	let number = value[key].as_f64().filter(|number| number.fract() == 0.0 && (0.0..=usize::MAX as f64).contains(number)).ok_or_else(bad)?;
	Ok(number as usize)
}

fn string_at(value: &Json, key: &str) -> Result<String, String> {
	value[key].as_str().map(str::to_owned).ok_or_else(bad)
}

pub(crate) fn string(output: Output) -> Result<String, String> {
	output.value.as_str().map(str::to_owned).filter(|_| output.binaries.is_empty()).ok_or_else(bad)
}

pub(crate) fn bytes(mut output: Output) -> Result<Vec<u8>, String> {
	if !output.value.is_null() || output.binaries.len() != 1 {
		return Err(bad());
	}
	Ok(output.binaries.remove(0))
}

pub(crate) fn shape_output(shape: PdfShape) -> Output {
	Output::value(json!({ "page_count": shape.page_count, "aspect": encode_number(shape.aspect) }))
}

pub(crate) fn shape(output: Output) -> Result<PdfShape, String> {
	if !output.binaries.is_empty() {
		return Err(bad());
	}
	Ok(PdfShape { page_count: u32_at(&output.value, "page_count")?, aspect: f64_at(&output.value, "aspect")? })
}

pub(crate) fn page_sizes_output(sizes: Vec<(f64, f64)>) -> Output {
	Output::value(Json::Arr(sizes.into_iter().map(|(width, height)| json!([encode_number(width), encode_number(height)])).collect()))
}

pub(crate) fn page_sizes(output: Output) -> Result<Vec<(f64, f64)>, String> {
	if !output.binaries.is_empty() {
		return Err(bad());
	}
	output
		.value
		.as_arr()
		.ok_or_else(bad)?
		.iter()
		.map(|pair| {
			let pair = pair.as_arr().filter(|pair| pair.len() == 2).ok_or_else(bad)?;
			Ok((decode_number(&pair[0]).ok_or_else(bad)?, decode_number(&pair[1]).ok_or_else(bad)?))
		})
		.collect()
}

pub(crate) fn info_output(info: PdfInfo) -> Output {
	Output::value(json!({
		"path": info.path,
		"page_count": info.page_count,
		"mean_text_length": info.mean_text_length,
		"pages": info.pages.iter().map(PdfPageInfo::to_json).collect::<Vec<_>>(),
	}))
}

pub(crate) fn info(output: Output) -> Result<PdfInfo, String> {
	if !output.binaries.is_empty() {
		return Err(bad());
	}
	let pages = output.value["pages"]
		.as_arr()
		.ok_or_else(bad)?
		.iter()
		.map(|page| {
			Ok(PdfPageInfo {
				page: u32_at(page, "page")?,
				text_length: usize_at(page, "text_length")?,
				image_count: u32_at(page, "image_count")?,
				math_density: f64_at(page, "math_density")?,
			})
		})
		.collect::<Result<Vec<_>, String>>()?;
	Ok(PdfInfo {
		path: string_at(&output.value, "path")?,
		page_count: u32_at(&output.value, "page_count")?,
		mean_text_length: output.value["mean_text_length"].as_f64().filter(|number| number.fract() == 0.0 && *number >= 0.0).ok_or_else(bad)? as u64,
		pages,
	})
}

pub(crate) fn search_hits_output(hits: Vec<PdfSearchHit>) -> Output {
	Output::value(Json::Arr(hits.iter().map(PdfSearchHit::to_json).collect()))
}

pub(crate) fn search_hits(output: Output) -> Result<Vec<PdfSearchHit>, String> {
	if !output.binaries.is_empty() {
		return Err(bad());
	}
	output
		.value
		.as_arr()
		.ok_or_else(bad)?
		.iter()
		.map(|hit| Ok(PdfSearchHit { page: u32_at(hit, "page")?, line: u32_at(hit, "line")?, context: string_at(hit, "context")? }))
		.collect()
}

fn quote_box_json(b: QuoteBox) -> Json {
	json!({ "x": b.x, "y": b.y, "w": b.w, "h": b.h })
}

fn quote_box(value: &Json) -> Result<QuoteBox, String> {
	Ok(QuoteBox { x: f64_at(value, "x")?, y: f64_at(value, "y")?, w: f64_at(value, "w")?, h: f64_at(value, "h")? })
}

pub(crate) fn quote_boxes_output(boxes: Vec<QuoteBox>) -> Output {
	Output::value(Json::Arr(boxes.into_iter().map(quote_box_json).collect()))
}

pub(crate) fn quote_boxes(output: Output) -> Result<Vec<QuoteBox>, String> {
	if !output.binaries.is_empty() {
		return Err(bad());
	}
	output.value.as_arr().ok_or_else(bad)?.iter().map(quote_box).collect()
}

pub(crate) fn rendered_pages_output(pages: Vec<RenderedPdfPage>) -> Output {
	let value = Json::Arr(pages.iter().map(|page| Json::from(page.page)).collect());
	let binaries = pages.into_iter().map(|page| page.png).collect();
	Output { value, binaries }
}

pub(crate) fn rendered_pages(mut output: Output) -> Result<Vec<RenderedPdfPage>, String> {
	let pages = output.value.as_arr().ok_or_else(bad)?;
	if pages.len() != output.binaries.len() {
		return Err(bad());
	}
	pages
		.iter()
		.zip(output.binaries.drain(..))
		.map(|(page, png)| {
			let page = page.as_f64().filter(|number| number.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(number)).ok_or_else(bad)? as u32;
			Ok(RenderedPdfPage { page, png })
		})
		.collect()
}

pub(crate) fn bytes_output(bytes: Vec<u8>) -> Output {
	Output { value: Json::Null, binaries: vec![bytes] }
}

fn crop_json(crop: PageCrop) -> Json {
	json!([crop.left, crop.top, crop.right, crop.bottom])
}

fn crop(value: &Json) -> Result<PageCrop, String> {
	let sides = value.as_arr().filter(|sides| sides.len() == 4).ok_or_else(bad)?;
	Ok(PageCrop {
		left: sides[0].as_f64().ok_or_else(bad)?,
		top: sides[1].as_f64().ok_or_else(bad)?,
		right: sides[2].as_f64().ok_or_else(bad)?,
		bottom: sides[3].as_f64().ok_or_else(bad)?,
	})
}

fn piece_json(piece: Piece) -> Json {
	let parts: Vec<Json> = piece.parts.into_iter().map(|part| json!({ "page": part.page, "crop": crop_json(part.crop), "aspect": part.aspect })).collect();
	let labels: Vec<Json> = piece.labels.into_iter().map(|label| json!({ "label": label.label, "page": label.page, "y": label.y })).collect();
	let mark = piece.mark.map_or(Json::Null, quote_box_json);
	json!({ "parts": parts, "text": piece.text, "labels": labels, "mark": mark })
}

fn piece(value: &Json) -> Result<Piece, String> {
	let parts = value["parts"]
		.as_arr()
		.ok_or_else(bad)?
		.iter()
		.map(|part| Ok(PiecePart { page: u32_at(part, "page")?, crop: crop(&part["crop"])?, aspect: f64_at(part, "aspect")? }))
		.collect::<Result<Vec<_>, String>>()?;
	let labels = value["labels"]
		.as_arr()
		.ok_or_else(bad)?
		.iter()
		.map(|label| Ok(PieceLabel { label: string_at(label, "label")?, page: u32_at(label, "page")?, y: f64_at(label, "y")? }))
		.collect::<Result<Vec<_>, String>>()?;
	let mark = if value["mark"].is_null() { None } else { Some(quote_box(&value["mark"])?)};
	Ok(Piece { parts, text: string_at(value, "text")?, labels, mark })
}

pub(crate) fn found_output(found: Found) -> Output {
	let value = match found {
		Found::Piece(piece) => json!({ "kind": "piece", "piece": piece_json(piece) }),
		Found::Scan { aspect } => json!({ "kind": "scan", "aspect": aspect }),
		Found::Missing(lines) => json!({ "kind": "missing", "lines": lines }),
	};
	Output::value(value)
}

pub(crate) fn found(output: Output) -> Result<Found, String> {
	if !output.binaries.is_empty() {
		return Err(bad());
	}
	match output.value["kind"].as_str() {
		Some("piece") => Ok(Found::Piece(piece(&output.value["piece"])?)),
		Some("scan") => Ok(Found::Scan { aspect: f64_at(&output.value, "aspect")? }),
		Some("missing") => Ok(Found::Missing(output.value["lines"].as_arr().ok_or_else(bad)?.iter().map(|line| line.as_str().map(str::to_owned).ok_or_else(bad)).collect::<Result<Vec<_>, _>>()?)),
		_ => Err(bad()),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn ordinary_worker_values_round_trip() {
		let shape_value = PdfShape { page_count: 3, aspect: 0.75 };
		assert_eq!(shape(shape_output(shape_value.clone())), Ok(shape_value));

		let info_value = PdfInfo {
			path: "/tmp/notes.pdf".to_owned(),
			page_count: 1,
			mean_text_length: 12,
			pages: vec![PdfPageInfo { page: 1, text_length: 12, image_count: 0, math_density: 0.25 }],
		};
		assert_eq!(info(info_output(info_value.clone())), Ok(info_value));

		let pages = rendered_pages(rendered_pages_output(vec![RenderedPdfPage { page: 2, png: vec![1, 2, 3] }]));
		assert!(matches!(pages.as_deref(), Ok([RenderedPdfPage { page: 2, png }]) if png == &[1, 2, 3]));

		let found_value = Found::Scan { aspect: 1.25 };
		assert_eq!(found(found_output(found_value.clone())), Ok(found_value));
	}
}
