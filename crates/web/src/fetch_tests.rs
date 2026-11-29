//! web_fetch edge cases that the golden pages do not cover: what is sent and how redirects work.

use crate::fetch::{USER_AGENT, fetch_and_extract, is_http_url, is_pdf_url};
use crate::test_server::{Route, serve};

const SCRIPT_PAGE: &str = "<html><head><title>App</title></head><body><div id=root></div><script src=app.js></script></body></html>";

#[test]
fn pdf_addresses_are_told_by_the_path() {
	assert!(is_pdf_url("https://x.org/a/Paper.PDF"));
	assert!(is_pdf_url("https://x.org/a.pdf?download=1"));
	assert!(is_pdf_url("https://x.org/a.pdf#page=2"));
	assert!(!is_pdf_url("https://x.org/pdf"));
	assert!(!is_pdf_url("https://x.org/a.pdf/view"));
	assert!(!is_pdf_url("https://x.org/?file=a.pdf"));
	assert!(!is_pdf_url("not a url"));
}

#[test]
fn only_http_addresses_are_fetched() {
	assert!(is_http_url("http://x.org"));
	assert!(is_http_url("https://x.org/a"));
	assert!(!is_http_url("file:///etc/passwd"));
	assert!(!is_http_url("ftp://x.org/a"));
	assert!(!is_http_url("x.org"));
}

#[tokio::test]
async fn the_page_request_looks_like_a_browser() {
	let server = serve(|_| Some(Route::ok("text/plain", b"hi"))).await;
	fetch_and_extract(&format!("{}/a", server.origin)).await.unwrap();
	let seen = &server.requests()[0];
	assert_eq!(seen.header("user-agent"), Some(USER_AGENT));
	assert_eq!(seen.header("accept"), Some("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"));
	assert_eq!(seen.header("accept-language"), Some("en-US,en;q=0.9"));
	assert_eq!(seen.header("sec-fetch-mode"), Some("cors"));
}

#[tokio::test]
async fn the_source_line_names_the_address_after_redirects_without_its_fragment() {
	let server = serve(|path| match path {
		"/old" => Some(Route::redirect("/new#section")),
		"/new" => Some(Route::ok("text/plain", b"body")),
		_ => None,
	})
	.await;
	let text = fetch_and_extract(&format!("{}/old#top", server.origin)).await.unwrap();
	assert_eq!(text, format!("Source: {}/new (HTTP 200)\n\nbody", server.origin));
	let requests = server.requests();
	assert_eq!(requests.iter().map(|request| request.path.as_str()).collect::<Vec<_>>(), ["/old", "/new"]);
	assert_eq!(requests[1].header("referer"), None);
}

#[tokio::test]
async fn bad_addresses_fail_the_way_node_words_them() {
	assert_eq!(fetch_and_extract("not a url").await.unwrap_err(), "Failed to parse URL from not a url");
	assert_eq!(
		fetch_and_extract("http://user:pw@127.0.0.1/").await.unwrap_err(),
		"Request cannot be constructed from a URL that includes credentials: http://user:pw@127.0.0.1/"
	);
}

#[tokio::test]
async fn twenty_redirects_are_followed_and_the_twenty_first_fails() {
	let server = serve(|path| {
		let hop: u32 = path.strip_prefix("/hop/")?.parse().ok()?;
		Some(if hop < 21 { Route::redirect(&format!("/hop/{}", hop + 1)) } else { Route::ok("text/plain", b"arrived") })
	})
	.await;
	// 20 redirects from /hop/1 reach /hop/21.
	let text = fetch_and_extract(&format!("{}/hop/1", server.origin)).await.unwrap();
	assert!(text.ends_with("arrived"), "{text}");
	assert_eq!(fetch_and_extract(&format!("{}/hop/0", server.origin)).await.unwrap_err(), "fetch failed");
}

#[tokio::test]
async fn a_script_rendered_page_returns_an_error_after_one_request() {
	let server = serve(|_| Some(Route::ok("text/html", SCRIPT_PAGE.as_bytes()))).await;
	let error = fetch_and_extract(&format!("{}/app", server.origin)).await.unwrap_err();
	assert_eq!(error, "Could not extract readable content (the page may be JavaScript-rendered)");
	assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn the_body_reader_checks_chunked_responses_against_its_byte_limit() {
	let server = serve(|_| {
		let mut route = Route::ok("text/plain", b"2\r\nab\r\n2\r\ncd\r\n0\r\n\r\n");
		route.headers.push(("Transfer-Encoding".to_owned(), "chunked".to_owned()));
		Some(route)
	}).await;
	let response = crate::http::get(&server.origin, &[]).await.unwrap();
	assert_eq!(crate::http::read_body(response, 4, "Too large").await.unwrap(), b"abcd");
	let response = crate::http::get(&server.origin, &[]).await.unwrap();
	assert_eq!(crate::http::read_body(response, 3, "Too large").await.unwrap_err(), "Too large");
}

#[tokio::test]
async fn a_pdf_page_returns_a_pointer_after_one_request() {
	let server = serve(|_| Some(Route::ok("application/pdf", b"%PDF-1.4"))).await;
	let text = fetch_and_extract(&format!("{}/a", server.origin)).await.unwrap();
	assert!(text.starts_with("web_fetch: this URL is a PDF document"), "{text}");
	assert_eq!(server.requests().len(), 1);
}

#[test]
fn the_fetch_future_can_move_between_threads() {
	fn assert_send<T: Send>(_: &T) {}
	assert_send(&fetch_and_extract("http://127.0.0.1:1/"));
	assert_send(&crate::download::download_pdf("http://127.0.0.1:1/", std::path::Path::new("/nonexistent")));
}
