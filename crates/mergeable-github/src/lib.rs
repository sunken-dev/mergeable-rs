//! GitHub API client of the mergeable GitHub App.

mod client;
mod error;
mod js;
mod jwt;

pub use client::{GitHub, Installation, Response, expand};
pub use error::Error;
