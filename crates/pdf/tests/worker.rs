//! The pdfium thread: handles clone across tasks and share one reader.

mod common;

use common::{fixture, pdf};

// The three tests share the same bounded process-wide worker queue.
static PDF_TEST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn clones_work_across_tasks() {
	let _guard = PDF_TEST.lock().await;
	let Some(pdf) = pdf() else { return };
	let tasks: Vec<_> = (0..8)
		.map(|_| {
			let pdf = pdf.clone();
			gs_base::tasks::spawn("test", async move {
				let path = fixture("sample-3page.pdf");
				// A full bounded queue reports busy. Each clone can try again when space opens.
				tokio::time::timeout(std::time::Duration::from_secs(5), async {
					loop {
						match pdf.pdf_shape(&path).await {
							Err(error) if error == gs_pdf::BUSY => tokio::task::yield_now().await,
							result => break result,
						}
					}
				}).await.expect("PDF worker drained its queue")
			})
		})
		.collect();
	for task in tasks {
		assert_eq!(task.await.unwrap().unwrap().page_count, 3);
	}
}

#[tokio::test]
async fn a_failed_job_does_not_stop_the_next_one() {
	let _guard = PDF_TEST.lock().await;
	let Some(pdf) = pdf() else { return };
	assert!(pdf.pdf_probe(&fixture("truncated.pdf")).await.is_err());
	assert!(pdf.pdf_probe(&fixture("two-lines.pdf")).await.is_ok());
}

#[tokio::test]
async fn a_second_handle_reuses_the_loaded_library() {
	let _guard = PDF_TEST.lock().await;
	let Some(first) = pdf() else { return };
	first.pdf_probe(&fixture("two-lines.pdf")).await.unwrap();
	let second = gs_pdf::Pdf::new(std::path::Path::new("/nowhere"));
	second.pdf_probe(&fixture("two-lines.pdf")).await.unwrap();
}
