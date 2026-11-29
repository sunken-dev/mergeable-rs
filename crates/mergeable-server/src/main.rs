//! The `mergeable` binary.

fn main() -> anyhow::Result<()> {
    let _clock = mergeable_core::clock::clock_from_env(|name| std::env::var_os(name))?;
    Ok(())
}
