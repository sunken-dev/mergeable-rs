//! The messages Node 20's `fetch` (undici 6.24.1) gives a request that gets no response.
//!
//! `@octokit/request` 8.2.0's `fetchWrapper` reports a failed `fetch` as a status-500
//! `RequestError` with the message of the error's cause (`dist-node/index.js:143-160`). The texts
//! below were measured in `mergeable-js-sut:6f55264` (Node 20.20.2) through `@octokit/request`;
//! `Body Timeout Error` is undici's `BodyTimeoutError` default message, read from the image's
//! `node` binary.

use std::collections::HashMap;
use std::error::Error as StdError;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::Host;

/// undici's `connectTimeout` in milliseconds, as its message names it.
const CONNECT_TIMEOUT_MS: u64 = 10_000;

/// The part of the exchange a request failed in.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Stage {
    /// Connecting, sending the request or waiting for the response head.
    Head,
    /// Reading the response body.
    Body,
}

/// Resolves host names with `getaddrinfo`, as Node's `dns.lookup` does, and keeps the latest
/// addresses of each name for the messages of failed connections.
#[derive(Clone, Debug, Default)]
pub(crate) struct Resolver(Arc<Mutex<HashMap<String, Vec<IpAddr>>>>);

/// A failed lookup, with Node's message for it.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct LookupError(String);

impl Resolve for Resolver {
    fn resolve(&self, name: Name) -> Resolving {
        let resolver = self.clone();
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|error| Box::new(LookupError(getaddrinfo_message(&error, &host))))?
                .collect();
            resolver
                .addresses()
                .insert(host, addresses.iter().map(SocketAddr::ip).collect());
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

impl Resolver {
    fn addresses(&self) -> MutexGuard<'_, HashMap<String, Vec<IpAddr>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// undici's message for `error`, which happened at `stage`; reqwest's text, with its
    /// sources, for a failure this does not know.
    pub(crate) fn message(&self, error: &reqwest::Error, stage: Stage) -> String {
        let sources = || chain(error);
        if let Some(lookup) = sources().find_map(|e| e.downcast_ref::<LookupError>()) {
            return lookup.0.clone();
        }
        let io_kinds: Vec<io::ErrorKind> = sources()
            .filter_map(|e| e.downcast_ref::<io::Error>())
            .map(io::Error::kind)
            .collect();
        let url = error.url();
        let known = if error.is_connect() {
            if error.is_timeout() || io_kinds.contains(&io::ErrorKind::TimedOut) {
                url.and_then(|url| self.connect_timeout(url))
            } else if io_kinds.contains(&io::ErrorKind::ConnectionRefused) {
                url.and_then(|url| self.refused(url))
            } else {
                None
            }
        } else if error.is_timeout() {
            Some(match stage {
                Stage::Head => "Headers Timeout Error".to_owned(),
                Stage::Body => "Body Timeout Error".to_owned(),
            })
        } else if io_kinds.contains(&io::ErrorKind::ConnectionReset) {
            Some("read ECONNRESET".to_owned())
        } else if io_kinds.contains(&io::ErrorKind::UnexpectedEof)
            || sources().any(|e| {
                e.downcast_ref::<hyper::Error>()
                    .is_some_and(hyper::Error::is_incomplete_message)
            })
        {
            Some("other side closed".to_owned())
        } else {
            None
        };
        known.unwrap_or_else(|| error_chain(error))
    }

    /// The addresses Node's `net.connect` tries for `url`'s host, in its order, and the port;
    /// `None` for a name that has not been resolved.
    fn attempts(&self, url: &Url) -> Option<(Vec<IpAddr>, u16)> {
        let port = url.port_or_known_default()?;
        let addresses = match url.host()? {
            Host::Ipv4(ip) => vec![IpAddr::V4(ip)],
            Host::Ipv6(ip) => vec![IpAddr::V6(ip)],
            Host::Domain(name) => attempt_order(self.addresses().get(name)?),
        };
        Some((addresses, port))
    }

    /// undici's `onConnectTimeout`: the host as the URL names it when one address is tried,
    /// else every address tried (all of them: Node gives each 250 ms).
    fn connect_timeout(&self, url: &Url) -> Option<String> {
        let (addresses, port) = self.attempts(url)?;
        let tried = if let [address] = addresses.as_slice() {
            let host = match url.host()? {
                Host::Domain(name) => name.to_owned(),
                _ => address.to_string(),
            };
            format!("attempted address: {host}:{port}")
        } else {
            let all: Vec<String> = addresses
                .iter()
                .map(|address| format!("{address}:{port}"))
                .collect();
            format!("attempted addresses: {}", all.join(", "))
        };
        Some(format!(
            "Connect Timeout Error ({tried}, timeout: {CONNECT_TIMEOUT_MS}ms)"
        ))
    }

    /// Node's error for a refused connection: `connect ECONNREFUSED <address>:<port>` for one
    /// address, and an `AggregateError` with an empty message for several.
    fn refused(&self, url: &Url) -> Option<String> {
        let (addresses, port) = self.attempts(url)?;
        Some(match addresses.as_slice() {
            [address] => format!("connect ECONNREFUSED {address}:{port}"),
            _ => String::new(),
        })
    }
}

/// The order of `lookupAndConnectMultiple` (Node 20 `lib/net.js`): each address once, the
/// families alternating, starting with the family of the first address.
///
/// ASSUMPTION (unverified): the port's `getaddrinfo` call returns a host's addresses in the
/// order Node's `dns.lookup` gets them; for a mixed-family host the hints differ. The order
/// shows only in a multi-address connect-timeout message (gatekeeper decision 9 item 5).
fn attempt_order(addresses: &[IpAddr]) -> Vec<IpAddr> {
    let Some(first) = addresses.first() else {
        return Vec::new();
    };
    let mut preferred = Vec::new();
    let mut other = Vec::new();
    for address in addresses {
        let group = if address.is_ipv4() == first.is_ipv4() {
            &mut preferred
        } else {
            &mut other
        };
        if !group.contains(address) {
            group.push(*address);
        }
    }
    let mut order = Vec::with_capacity(preferred.len() + other.len());
    for i in 0..preferred.len().max(other.len()) {
        order.extend(preferred.get(i));
        order.extend(other.get(i));
    }
    order
}

/// Node's `getaddrinfo <code> <host>` for a failed lookup. Rust reports `gai_strerror`'s text,
/// so the code is read from the texts of glibc and macOS; Node reports `EAI_NONAME` and
/// `EAI_NODATA` as `ENOTFOUND`. Other failures keep Rust's text.
fn getaddrinfo_message(error: &io::Error, host: &str) -> String {
    let text = error.to_string().to_lowercase();
    let code = if text.contains("temporary failure in name resolution") {
        "EAI_AGAIN"
    } else if text.contains("name or service not known")
        || text.contains("nodename nor servname provided")
        || text.contains("no address associated with")
    {
        "ENOTFOUND"
    } else if text.contains("non-recoverable failure in name resolution") {
        "EAI_FAIL"
    } else {
        return format!("getaddrinfo {host}: {error}");
    };
    format!("getaddrinfo {code} {host}")
}

/// `error` and its sources.
fn chain<'a>(
    error: &'a (dyn StdError + 'static),
) -> impl Iterator<Item = &'a (dyn StdError + 'static)> {
    std::iter::successors(Some(error), |&error| error.source())
}

/// An error and its sources, as one line.
pub(crate) fn error_chain(error: &dyn StdError) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::net::IpAddr;

    use reqwest::Url;

    use super::{Resolver, attempt_order, getaddrinfo_message};

    fn ips(addresses: &[&str]) -> Vec<IpAddr> {
        addresses.iter().map(|a| a.parse().unwrap()).collect()
    }

    fn resolved(name: &str, addresses: &[&str]) -> Resolver {
        let resolver = Resolver::default();
        resolver.addresses().insert(name.to_owned(), ips(addresses));
        resolver
    }

    #[test]
    fn addresses_alternate_families_from_the_first_like_node() {
        assert_eq!(
            attempt_order(&ips(&["10.0.0.1", "10.0.0.2", "fd00::1", "10.0.0.1"])),
            ips(&["10.0.0.1", "fd00::1", "10.0.0.2"])
        );
        assert_eq!(
            attempt_order(&ips(&["fd00::1", "fd00::2", "10.0.0.1"])),
            ips(&["fd00::1", "10.0.0.1", "fd00::2"])
        );
        assert_eq!(attempt_order(&[]), Vec::<IpAddr>::new());
    }

    #[test]
    fn connect_timeouts_name_what_node_tried() {
        // Measured in mergeable-js-sut:6f55264 with SYNs to 10.9.9.0/24 and fd00::/64 dropped.
        let one = resolved("one", &["10.9.9.9"]);
        let two = resolved("two", &["10.9.9.9", "10.9.9.8"]);
        for (resolver, url, expected) in [
            (
                &one,
                "http://one:81/x",
                "Connect Timeout Error (attempted address: one:81, timeout: 10000ms)",
            ),
            (
                &two,
                "http://two:81/x",
                "Connect Timeout Error (attempted addresses: 10.9.9.9:81, 10.9.9.8:81, timeout: 10000ms)",
            ),
            (
                &one,
                "http://10.9.9.9:81/x",
                "Connect Timeout Error (attempted address: 10.9.9.9:81, timeout: 10000ms)",
            ),
            (
                &one,
                "https://one/x",
                "Connect Timeout Error (attempted address: one:443, timeout: 10000ms)",
            ),
        ] {
            let url = Url::parse(url).unwrap();
            assert_eq!(resolver.connect_timeout(&url).as_deref(), Some(expected));
        }
        assert_eq!(
            one.connect_timeout(&Url::parse("http://unresolved/x").unwrap()),
            None
        );
    }

    #[test]
    fn refused_connections_name_the_one_address_like_node() {
        // Measured in mergeable-js-sut:6f55264: one address (a literal or a name) gives
        // "connect ECONNREFUSED <address>:<port>", several give "".
        let one = resolved("one", &["127.0.0.1"]);
        let two = resolved("rtwo", &["127.0.0.1", "127.0.0.2"]);
        for (resolver, url, expected) in [
            (
                &one,
                "http://one:59999/x",
                "connect ECONNREFUSED 127.0.0.1:59999",
            ),
            (
                &one,
                "http://127.0.0.1:59999/x",
                "connect ECONNREFUSED 127.0.0.1:59999",
            ),
            (
                &one,
                "http://[::1]:59999/x",
                "connect ECONNREFUSED ::1:59999",
            ),
            (&two, "http://rtwo:59999/x", ""),
        ] {
            let url = Url::parse(url).unwrap();
            assert_eq!(resolver.refused(&url).as_deref(), Some(expected), "{url}");
        }
    }

    #[test]
    fn lookup_failures_carry_nodes_codes() {
        let failure =
            |text: &str| io::Error::other(format!("failed to lookup address information: {text}"));
        for (text, expected) in [
            (
                "Temporary failure in name resolution",
                "getaddrinfo EAI_AGAIN no-such-host.invalid",
            ),
            (
                "Name or service not known",
                "getaddrinfo ENOTFOUND no-such-host.invalid",
            ),
            (
                "No address associated with hostname",
                "getaddrinfo ENOTFOUND no-such-host.invalid",
            ),
            (
                "nodename nor servname provided, or not known",
                "getaddrinfo ENOTFOUND no-such-host.invalid",
            ),
            (
                "Non-recoverable failure in name resolution",
                "getaddrinfo EAI_FAIL no-such-host.invalid",
            ),
        ] {
            assert_eq!(
                getaddrinfo_message(&failure(text), "no-such-host.invalid"),
                expected
            );
        }
    }
}
