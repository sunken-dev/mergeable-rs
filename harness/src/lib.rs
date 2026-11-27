//! Black-box behaviour harness for the mergeable GitHub App.

pub mod compare;
pub mod docker;
pub mod expected;
pub mod fake_github;
pub mod fake_jira;
pub mod fixtures;
pub mod fuzz;
pub mod keys;
pub mod normalize;
pub mod observe;
pub mod run;
pub mod scenario;
pub mod sut;
pub mod webhook;
