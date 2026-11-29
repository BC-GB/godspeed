//! The address guard, including its effect on host resolution and redirects.

use std::net::IpAddr;

use reqwest::Url;
use reqwest::dns::Resolve;

use super::{PublicOnly, REFUSED, check, is_non_global, was_refused};
use crate::fetch::fetch_and_extract;
use crate::test_server::{Route, serve};

#[test]
fn non_global_addresses_are_told_apart_from_public_ones() {
	let refused = [
		"0.1.2.3", "10.0.0.1", "100.64.0.1", "100.127.255.255", "127.8.9.10", "169.254.1.1", "172.16.0.1", "172.31.255.255",
		"192.0.0.1", "192.0.2.1", "192.88.99.1", "192.168.1.1", "198.18.0.1", "198.51.100.1", "203.0.113.1", "224.0.0.1", "255.255.255.255",
		"::", "::1", "::ffff:100.64.0.1", "::ffff:127.0.0.1", "64:ff9b::808:808", "2001::1", "2001:db8::1", "2002::1",
		"3fff::1", "fc00::1", "fd12:3456::1", "fe80::1", "fec0::1", "ff00::1",
	];
	let allowed = ["8.8.8.8", "1.1.1.1", "100.63.255.255", "100.128.0.1", "172.15.0.1", "172.32.0.1", "192.169.0.1", "169.255.0.1", "2606:4700::1111", "::ffff:8.8.8.8"];
	for ip in refused {
		assert!(is_non_global(ip.parse::<IpAddr>().unwrap()), "{ip} should be refused");
	}
	for ip in allowed {
		assert!(!is_non_global(ip.parse::<IpAddr>().unwrap()), "{ip} should be allowed");
	}
}

#[test]
fn addresses_are_checked_as_written() {
	let refused = [
		"http://localhost/",
		"http://LOCALHOST:8080/a",
		"http://localhost./",
		"http://app.localhost/",
		"http://10.0.0.1/",
		"http://100.64.0.1/",
		"https://user@example.com/",
		"http://[::1]:3000/",
		"http://[fd00::1]/",
		"http://[::ffff:7f00:2]/",
		// The URL parser reads these as 127.0.0.2 and 10.0.0.1.
		"http://2130706434/",
		"http://0x0a.0.0.1/",
		"http://127.0.0.2/",
		"ftp://example.com/a",
		"file:///etc/hosts",
	];
	for url in refused {
		assert!(check(&Url::parse(url).unwrap()).is_err(), "{url} should be refused");
	}
	for url in ["https://example.com/a", "http://8.8.8.8/", "https://[2606:4700::1111]/", "http://localhost.example.com/"] {
		assert!(check(&Url::parse(url).unwrap()).is_ok(), "{url} should be allowed");
	}
}

#[tokio::test]
async fn a_name_that_resolves_to_this_computer_is_refused() {
	let Err(err) = PublicOnly.resolve("localhost".parse().unwrap()).await else { panic!("localhost resolved") };
	assert!(was_refused(err.as_ref()));
}

#[tokio::test]
async fn the_resolver_refusal_reaches_the_caller_through_reqwest() {
	let client = reqwest::Client::builder().dns_resolver(PublicOnly).no_proxy().build().unwrap();
	let err = client.get("http://localhost:1/").send().await.unwrap_err();
	assert!(was_refused(&err));
}

#[tokio::test]
async fn a_redirect_to_a_local_address_is_refused() {
	let server = serve(|path| match path {
		"/loopback" => Some(Route::redirect("http://127.0.0.2:9/")),
		"/name" => Some(Route::redirect("http://localhost:9/")),
		"/lan" => Some(Route::redirect("http://192.168.1.1/")),
		"/file" => Some(Route::redirect("file:///etc/hosts")),
		_ => None,
	})
	.await;
	for path in ["/loopback", "/name", "/lan"] {
		assert_eq!(fetch_and_extract(&format!("{}{path}", server.origin)).await.unwrap_err(), REFUSED, "{path}");
	}
	// reqwest refuses a redirect off http(s) by itself.
	assert!(fetch_and_extract(&format!("{}/file", server.origin)).await.is_err());
}

#[tokio::test]
async fn the_pdf_download_is_guarded_too() {
	let error = crate::download::download_pdf("http://192.168.0.10/paper.pdf", std::path::Path::new("/nonexistent")).await.unwrap_err();
	assert_eq!(error, REFUSED);
}
