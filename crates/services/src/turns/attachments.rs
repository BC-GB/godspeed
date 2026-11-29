//! A message's files as the parts the agent reads (attachments.ts): each picture upright, resized
//! and re-encoded inline (gs_media), each PDF saved by `save_pdf` (beside the lesson, or the cheat
//! sheet) with a note naming its path. A file that is not what it claims is a 400.

use std::borrow::Cow;
use std::path::Path;

use gs_base::base64;
use gs_base::config::resolve;
use gs_base::hash::sha256_hex;
use gs_base::text::slice16;
use gs_core::messages::attachments::{ChatAttachment, PdfReader, is_pdf_type, pdf_file_name, pdf_note, pdf_note_of};
use gs_core::messages::input_events::ChatInputError;
use gs_core::messages::role::Role;
use gs_json::{Json, json};

use crate::App;

/// Why the files could not be stored.
#[derive(Debug, PartialEq)]
pub enum AttachmentError {
	/// A file that is not what it claims: the honest 400.
	Input(ChatInputError),
	/// `save_pdf` failed (a throw: the route's 500).
	Save(String),
}

/// `save_pdf(file_name, bytes)`: saves a PDF and returns its path.
type SavePdf<'a> = dyn FnMut(&str, &[u8]) -> Result<String, String> + 'a;

/// Stores the files in order, each PDF's note worded for `reader`. A PDF listed before a bad file
/// is already saved when the error comes back, as in the TS.
pub fn store_attachments(attachments: &[ChatAttachment], reader: PdfReader, save_pdf: &mut SavePdf) -> Result<Vec<Json>, AttachmentError> {
	let mut parts = Vec::with_capacity(attachments.len());
	for attachment in attachments {
		let bytes = base64::decode(&attachment.data);
		let part = if is_pdf_type(&attachment.mime_type) { pdf_part(&attachment.name, &bytes, reader, save_pdf)? } else { image_part(&attachment.name, &bytes)? };
		parts.push(part);
	}
	Ok(parts)
}

fn pdf_part(name: &str, bytes: &[u8], reader: PdfReader, save_pdf: &mut SavePdf) -> Result<Json, AttachmentError> {
	if !bytes.starts_with(b"%PDF-") {
		return Err(AttachmentError::Input(ChatInputError(format!("{name} is not a PDF."))));
	}
	let path = save_pdf(&pdf_file_name(name, &sha256_hex(bytes)), bytes).map_err(AttachmentError::Save)?;
	Ok(pdf_note(name, &path, reader))
}

/// The first few pages of a stored learner attachment, read by the app's PDF worker.
pub(crate) async fn pdf_excerpt(app: &App, path: &Path) -> String {
	match app.pdf.pdf_extract(path, "1-4").await {
		Ok(text) => format!("Text excerpt (first 4 pages, up to 8,000 characters):\n{}", slice16(&text, 0, Some(8_000))),
		Err(_) => "The PDF's text could not be read.".to_owned(),
	}
}

/// Saves the chat's attachments. In Talk the excerpt sits beside the note used by the chip and
/// import, in the record that the turn writes ahead.
pub(super) async fn chat_attachments(app: &App, chat_id: &str, files: Option<&[ChatAttachment]>, talk: bool) -> Result<Vec<Json>, AttachmentError> {
	let Some(files) = files else { return Ok(Vec::new()) };
	let mut save = |name: &str, bytes: &[u8]| app.stores.chats.save_attachment(chat_id, name, bytes).map(|p| p.to_string_lossy().into_owned());
	let reader = if talk { PdfReader::OwnTools } else { PdfReader::PdfTool };
	let mut parts = store_attachments(files, reader, &mut save)?;
	if talk {
		prepare_talk_pdfs(app, &mut parts).await;
	}
	Ok(parts)
}

async fn prepare_talk_pdfs(app: &App, parts: &mut [Json]) {
	for part in parts {
		if let Some((_, path)) = pdf_note_of(part["text"].str_or_empty()) {
			let excerpt = pdf_excerpt(app, Path::new(&path)).await;
			if let Some(obj) = part.as_obj_mut() {
				obj.insert("pdfExcerpt", excerpt);
			}
		}
	}
}

/// What the agent reads. In Talk, the saved note is replaced with the PDF excerpt and import
/// reference. An older note can still name the file for import.
pub(super) fn attachment_context(messages: &[Json], talk: bool) -> Cow<'_, [Json]> {
	if !talk {
		return Cow::Borrowed(messages);
	}
	let mut projected = messages.to_vec();
	for message in projected.iter_mut().filter(|message| Role::User.is(message)) {
		let Some(parts) = message.as_obj_mut().and_then(|obj| obj.get_mut("content")).and_then(Json::as_arr_mut) else { continue };
		for part in parts {
			if let Some((name, path)) = pdf_note_of(part["text"].str_or_empty()) {
				let excerpt = part["pdfExcerpt"].as_str().unwrap_or("Attach the PDF again to include its text.");
				*part = json!({ "type": "text", "text": format!("[Attached PDF] {name}\nPath for add_space_file only: {path}\n{excerpt}") });
			}
		}
	}
	Cow::Owned(projected)
}

/// The learner's own name for a PDF they attached in a chat, from the note beside it in that
/// chat's record: the saved file's name starts with its content's hash. None for any other path.
pub(crate) fn attached_pdf_name(app: &App, path: &str) -> Option<String> {
	let at = resolve(Path::new(path));
	let chat_dir = at.parent().filter(|dir| dir.parent() == Some(resolve(&app.paths.chats).as_path()))?;
	let record = app.stores.chats.get_chat(chat_dir.file_name()?.to_str()?)?;
	let notes = record["messages"].items().iter().flat_map(|m| m["content"].items()).filter_map(|part| pdf_note_of(part["text"].as_str()?));
	notes.into_iter().find(|(_, saved)| resolve(Path::new(saved)) == at).map(|(name, _)| name)
}

fn image_part(name: &str, bytes: &[u8]) -> Result<Json, AttachmentError> {
	let image = gs_media::attach::normalize_image(name, bytes).map_err(|message| AttachmentError::Input(ChatInputError(message)))?;
	Ok(json!({ "type": "image", "data": base64::encode(&image.bytes), "mimeType": image.mime_type }))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn file(name: &str, mime_type: &str, data: &str) -> ChatAttachment {
		ChatAttachment { name: name.to_owned(), mime_type: mime_type.to_owned(), data: data.to_owned() }
	}

	#[test]
	fn pdfs_are_saved_by_content_and_bad_files_refused_in_order() {
		let mut saved: Vec<String> = Vec::new();
		let mut save = |name: &str, bytes: &[u8]| {
			assert!(bytes.starts_with(b"%PDF-"));
			saved.push(name.to_owned());
			Ok(format!("/lessons/{name}"))
		};
		let pdf = base64::encode(b"%PDF-1.4 tiny");
		let parts = store_attachments(&[file("Notes.pdf", "application/pdf", &pdf)], PdfReader::PdfTool, &mut save).unwrap();
		let hash = sha256_hex(b"%PDF-1.4 tiny");
		assert_eq!(parts[0]["text"].as_str().unwrap(), format!("[Attached PDF] Notes.pdf\nPath: /lessons/{}-Notes.pdf\nRead it with the pdf tool when you need its content.", &hash[..12]));
		let panel = store_attachments(&[file("Notes.pdf", "application/pdf", &pdf)], PdfReader::OwnTools, &mut save).unwrap();
		assert_eq!(panel[0]["text"].as_str().unwrap(), format!("[Attached PDF] Notes.pdf\nPath: /lessons/{}-Notes.pdf\nRead it when you need its content.", &hash[..12]));
		let fake = base64::encode(b"not a pdf");
		let err = store_attachments(&[file("a.pdf", "application/pdf", &pdf), file("b.pdf", "application/pdf", &fake)], PdfReader::PdfTool, &mut save).unwrap_err();
		assert_eq!(err, AttachmentError::Input(ChatInputError("b.pdf is not a PDF.".to_owned())));
		let err = store_attachments(&[file("c.png", "image/png", &fake)], PdfReader::PdfTool, &mut save).unwrap_err();
		assert_eq!(err, AttachmentError::Input(ChatInputError("Can't read c.png.".to_owned())));
		assert_eq!(saved.len(), 3);
	}

	#[test]
	fn a_failed_save_is_not_a_bad_input() {
		let mut save = |_: &str, _: &[u8]| Err("EACCES".to_owned());
		let pdf = base64::encode(b"%PDF-x");
		assert_eq!(store_attachments(&[file("a.pdf", "application/pdf", &pdf)], PdfReader::PdfTool, &mut save).unwrap_err(), AttachmentError::Save("EACCES".to_owned()));
	}
}
