//! GitHub API client of the mergeable GitHub App.

mod client;
#[cfg_attr(not(test), expect(dead_code, reason = "the app JWT is its only user"))]
mod js;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the installation client signs its token requests with the app JWT"
    )
)]
mod jwt;

pub use client::expand;
