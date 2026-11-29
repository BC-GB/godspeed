//! Keeps web_fetch and the PDF download on the public web, so a page or a search result cannot
//! point them at this computer or the home network. The address is checked as written, on every
//! redirect, and once its name is resolved, against every address it resolves to.

use std::error::Error;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;

pub(crate) const REFUSED: &str = "That address is on this computer or a private network, and godspeed only reads public web pages.";

#[derive(Debug)]
pub(crate) struct Refused;

impl fmt::Display for Refused {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(REFUSED)
	}
}

impl Error for Refused {}

/// Reject non-global and special-purpose addresses, including IPv4 carried in IPv6.
fn is_non_global(ip: IpAddr) -> bool {
	match ip {
		IpAddr::V4(v4) => matches!(v4.octets(),
			[0 | 10 | 127 | 224..=255, ..]
				| [100, 64..=127, ..]
				| [169, 254, ..]
				| [172, 16..=31, ..]
				| [192, 0, 0 | 2, _]
				| [192, 88, 99, _]
				| [192, 168, ..]
				| [198, 18 | 19, ..]
				| [198, 51, 100, _]
				| [203, 0, 113, _]
		),
		IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
			Some(v4) => is_non_global(IpAddr::V4(v4)),
			None => {
				let [first, second, ..] = v6.segments();
				// Only 2000::/3 global unicast, excluding special-purpose, transition and documentation ranges.
				!(0x2000..=0x3fff).contains(&first)
					|| matches!((first, second), (0x2001, 0..=0x01ff | 0x0db8) | (0x2002, _) | (0x3fff, 0..=0x0fff))
			}
		},
	}
}

/// Check that `url` is a public HTTP(S) address without embedded credentials.
pub(crate) fn check(url: &Url) -> Result<(), Refused> {
	if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
		return Err(Refused);
	}
	let host = url.host_str().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
	if host == "localhost" || host.ends_with(".localhost") {
		return Err(Refused);
	}
	match host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
		Ok(ip) if is_non_global(ip) && !test_server(ip) => Err(Refused),
		_ => Ok(()),
	}
}

/// The tests' local servers listen on 127.0.0.1; every other local address stays refused there.
fn test_server(ip: IpAddr) -> bool {
	cfg!(feature = "test-support") && ip == IpAddr::V4(Ipv4Addr::LOCALHOST)
}

/// Follows up to `max` redirects, each one checked like the first address.
pub(crate) fn redirects(max: usize) -> Policy {
	let limited = Policy::limited(max);
	Policy::custom(move |attempt| match check(attempt.url()) {
		Ok(()) => limited.redirect(attempt),
		Err(refused) => attempt.error(refused),
	})
}

/// The system resolver, refusing a name when any address it gives is non-global, so a
/// public-looking name cannot lead to this computer.
pub(crate) struct PublicOnly;

impl Resolve for PublicOnly {
	fn resolve(&self, name: Name) -> Resolving {
		let host = name.as_str().to_owned();
		Box::pin(async move {
			let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
			if addrs.iter().any(|addr| is_non_global(addr.ip())) {
				return Err(Box::new(Refused) as Box<dyn Error + Send + Sync>);
			}
			Ok(Box::new(addrs.into_iter()) as Addrs)
		})
	}
}

/// Whether a request failed because the guard refused an address.
pub(crate) fn was_refused(err: &(dyn Error + 'static)) -> bool {
	let mut next = Some(err);
	while let Some(err) = next {
		if err.is::<Refused>() {
			return true;
		}
		next = err.source();
	}
	false
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
