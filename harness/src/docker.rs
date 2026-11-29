//! Docker plumbing for running a SUT (the JS or the Rust app) in isolation.
//!
//! Topology per scenario run (plan Task 2, network contract): an `--internal`
//! network without egress; the SUT container joins only that network; a relay
//! container joins the default bridge and the internal network (alias
//! `relay`). The relay forwards fixed ports to the fakes listening on the
//! host via `host-gateway`; requests to the SUT go through `docker exec`
//! into the relay. A scenario's Redis joins only the internal network (alias
//! `redis`). Neither the SUT nor Redis publishes a port.
//!
//! Every resource carries the label [`LABEL`] and is removed when its guard is
//! dropped. Containers must be dropped before the network and volume they use.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Output;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, bail};
use tokio::process::Command;

/// Upstream mergeable commit the reference submodule and the JS image are pinned to.
pub const REFERENCE_COMMIT: &str = "6f552642173530981daf7bd8a0ba8483c6f0f882";
/// Tag of the JS SUT image built by `cargo xtask js-image`.
pub const JS_SUT_IMAGE: &str = "mergeable-js-sut:6f55264";
/// Tag of the Rust SUT image built by `cargo xtask rust-image`: the
/// workspace's `mergeable` binary with the `test-hooks` feature.
pub const RUST_SUT_IMAGE: &str = "mergeable-rust-sut:dev";
/// Relay image: socat on Alpine, pinned by digest.
pub const RELAY_IMAGE: &str =
    "alpine/socat:1.8.1.3@sha256:5aa280c6fc5bee94dbd2bbdf2a58d30f50396eaa110be84b03636945b157ae68";
/// Redis for scenarios that declare `redis:`: Redis 7.4, pinned by its
/// multi-platform index digest.
pub const REDIS_IMAGE: &str =
    "redis:7.4.12@sha256:6b645a37f49b0546582468706b32e71a8b7fbb5ba4583d0f9e27a8004716b738";
/// Port Redis listens on inside the internal network.
pub const REDIS_PORT: u16 = 6379;
/// Longest wait for Redis to answer `PING` after start.
const REDIS_BOOT_TIMEOUT: Duration = Duration::from_secs(30);
/// Label set on every network and container the harness creates.
pub const LABEL: &str = "mergeable-harness";

/// Where a [`CoverageVolume`] is mounted in the SUT (`NODE_V8_COVERAGE`).
pub const COVERAGE_DIR: &str = "/coverage";
/// Port the SUT listens on inside the internal network.
pub const SUT_PORT: u16 = 3000;
/// Relay port forwarding to the fake GitHub.
pub const RELAY_GITHUB_PORT: u16 = 8080;
/// Relay port forwarding to the fake Jira. Port 80, because jira-client gets
/// the host name without a port from mergeable (`JIRA_HOST`) and uses the
/// protocol's default port.
pub const RELAY_JIRA_PORT: u16 = 80;
/// Relay port forwarding to the fake web host (`diff_url`).
pub const RELAY_WEB_PORT: u16 = 8082;
/// Relay port forwarding to the fake webhook proxy (`WEBHOOK_PROXY_URL`).
pub const RELAY_PROXY_PORT: u16 = 8083;

const HOST_ALIAS: &str = "host.docker.internal";

/// Accept-queue length of every relay listener. socat's default is 5: a
/// burst of more concurrent connection attempts than the queue holds (the
/// SUT opens one connection per concurrent request) gets SYNs dropped, and
/// the client retries only after its retransmission timeout (1 s), past the
/// quiescence wait. Linux caps the value at `net.core.somaxconn` (4096
/// since 5.4); a drop that still happens fails the run
/// (`RunningSut::verify_relay_accepted`).
const RELAY_BACKLOG: u32 = 4096;

/// A name fragment unique to this call within the machine.
#[must_use]
pub fn run_id() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:x}-{}-{n}", std::process::id())
}

/// Parses the start time out of the name of a resource created from [`run_id`]
/// (`mh-<kind>-<run_id>[-suffix]`).
fn started_at(name: &str) -> Option<SystemTime> {
    let nanos = name.splitn(3, '-').nth(2)?.split('-').next()?;
    let nanos = u64::from_str_radix(nanos, 16).ok()?;
    Some(UNIX_EPOCH + Duration::from_nanos(nanos))
}

/// Whether `name` was created more than `min_age` before `now`.
fn is_stale(name: &str, now: SystemTime, min_age: Duration) -> bool {
    started_at(name)
        .and_then(|started| now.duration_since(started).ok())
        .is_some_and(|age| age > min_age)
}

/// Removes labelled containers, then networks, then volumes that are older than
/// `min_age`: leftovers of runs that were killed before their guards dropped.
/// Younger resources may belong to tests running concurrently and are kept.
/// Failures are ignored; the next run tries again.
pub async fn remove_stale(min_age: Duration) {
    let label = format!("label={LABEL}");
    let now = SystemTime::now();
    for (list, remove) in [
        (
            [
                "ps",
                "--all",
                "--filter",
                label.as_str(),
                "--format",
                "{{.Names}}",
            ],
            ["rm", "--force", "--volumes"].as_slice(),
        ),
        (
            [
                "network",
                "ls",
                "--filter",
                label.as_str(),
                "--format",
                "{{.Name}}",
            ],
            ["network", "rm"].as_slice(),
        ),
        (
            [
                "volume",
                "ls",
                "--filter",
                label.as_str(),
                "--format",
                "{{.Name}}",
            ],
            ["volume", "rm", "--force"].as_slice(),
        ),
    ] {
        let Ok(listing) = docker(&list).await else {
            continue;
        };
        for name in listing.lines().filter(|name| is_stale(name, now, min_age)) {
            let mut args = remove.to_vec();
            args.push(name);
            let _ = docker_output(&args).await;
        }
    }
}

/// Runs `docker <args>` and returns its stdout.
///
/// # Errors
/// Fails when docker cannot be started or exits non-zero (the error carries stderr).
pub async fn docker(args: &[&str]) -> anyhow::Result<String> {
    let output = docker_output(args).await?;
    if !output.status.success() {
        bail!(
            "docker {} failed ({}): {}",
            describe(args),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The command line for error messages, with `--env` values elided (they
/// include the private key).
fn describe(args: &[&str]) -> String {
    let mut shown = Vec::with_capacity(args.len());
    let mut after_env = false;
    for arg in args {
        if after_env {
            shown.push(
                arg.split_once('=')
                    .map_or(*arg, |(name, _)| name)
                    .to_owned()
                    + "=…",
            );
        } else {
            shown.push((*arg).to_owned());
        }
        after_env = *arg == "--env";
    }
    shown.join(" ")
}

/// Runs `docker <args>` and returns its output whatever the exit status.
///
/// # Errors
/// Fails only when docker cannot be started.
pub async fn docker_output(args: &[&str]) -> anyhow::Result<Output> {
    Command::new("docker")
        .args(args)
        .kill_on_drop(true)
        .output()
        .await
        .context("running docker")
}

fn remove_now(args: &[&str]) {
    // Drop cannot await; a failed cleanup must not mask the test outcome.
    let _ = std::process::Command::new("docker")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// An `--internal` Docker network, removed on drop.
#[derive(Debug)]
pub struct Network {
    name: String,
}

impl Network {
    /// Creates `mh-net-<run_id>`.
    ///
    /// # Errors
    /// Fails when docker refuses to create the network.
    pub async fn create(run_id: &str) -> anyhow::Result<Self> {
        let name = format!("mh-net-{run_id}");
        docker(&["network", "create", "--internal", "--label", LABEL, &name]).await?;
        Ok(Self { name })
    }

    /// The Docker network name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        remove_now(&["network", "rm", &self.name]);
    }
}

/// A running container, force-removed on drop.
#[derive(Debug)]
pub struct Container {
    name: String,
}

impl Container {
    /// The Docker container name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Runs `docker exec <container> <cmd>` and returns its output whatever the exit status.
    ///
    /// # Errors
    /// Fails only when docker cannot be started.
    pub async fn exec(&self, cmd: &[&str]) -> anyhow::Result<Output> {
        let mut args = vec!["exec", self.name.as_str()];
        args.extend_from_slice(cmd);
        docker_output(&args).await
    }

    /// Runs `docker exec -i <container> <cmd>`, feeds it `input` on stdin
    /// (kept open until the command ends, so the peer never sees a half-close)
    /// and returns its stdout whatever the exit status.
    ///
    /// # Errors
    /// Fails when docker cannot be started or does not finish within `limit`.
    pub async fn exec_with_input(
        &self,
        cmd: &[&str],
        input: &[u8],
        limit: Duration,
    ) -> anyhow::Result<Vec<u8>> {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let mut child = Command::new("docker")
            .args(["exec", "-i", self.name.as_str()])
            .args(cmd)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("running docker exec")?;
        let mut stdin = child.stdin.take().context("docker exec stdin")?;
        let mut stdout = child.stdout.take().context("docker exec stdout")?;
        let mut stderr = child.stderr.take().context("docker exec stderr")?;
        let exchange = async {
            // stdin stays open until the command ends: closing it would
            // half-close the peer's connection, which Node's HTTP server
            // treats as an aborted request.
            let _ = stdin.write_all(input).await;
            let _ = stdin.flush().await;
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let (_, _) = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
            drop(stdin);
            (out, err)
        };
        let (out, err) = tokio::time::timeout(limit, exchange)
            .await
            .context("docker exec timed out")?;
        let _ = child.wait().await;
        if out.is_empty() && !err.is_empty() {
            bail!(
                "docker exec printed nothing; stderr: {}",
                String::from_utf8_lossy(&err).trim()
            );
        }
        Ok(out)
    }

    /// Stops the container gracefully (SIGTERM, then SIGKILL after 10 s), so the
    /// SUT can flush coverage. The container still exists afterwards.
    ///
    /// Only a SUT started with a coverage volume handles SIGTERM (the preload
    /// installs the handler when `NODE_V8_COVERAGE` is set). Otherwise node runs
    /// as PID 1 with the default disposition, ignores SIGTERM, and this waits the
    /// full 10 s for SIGKILL. Callers that need no flush just drop the
    /// [`Container`], which removes it with `rm --force`.
    ///
    /// # Errors
    /// Fails when docker fails to stop it.
    pub async fn stop(&self) -> anyhow::Result<()> {
        docker(&["stop", "--time", "10", &self.name])
            .await
            .map(drop)
    }

    /// The exit code if the container is no longer running, `None` while it runs.
    /// The container is not started with `--rm`, so its state and logs stay
    /// inspectable until it is dropped.
    ///
    /// # Errors
    /// Fails when docker cannot inspect the container or prints something unexpected.
    pub async fn exit_code(&self) -> anyhow::Result<Option<i64>> {
        let state = docker(&[
            "inspect",
            "--format",
            "{{.State.Running}} {{.State.ExitCode}}",
            &self.name,
        ])
        .await?;
        parse_state(&state)
    }

    /// The container's stdout and stderr so far, for diagnostics.
    ///
    /// # Errors
    /// Fails when docker cannot read the logs.
    pub async fn logs(&self) -> anyhow::Result<String> {
        let output = docker_output(&["logs", &self.name]).await?;
        Ok(format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        remove_now(&["rm", "--force", "--volumes", &self.name]);
    }
}

/// A named Docker volume that receives the SUT's V8 coverage files, removed on
/// drop. A named volume rather than a bind mount: no host path permissions or
/// file-sharing setup involved, and [`CoverageVolume::copy_to`] hands the files
/// over owned by the calling user.
#[derive(Debug)]
pub struct CoverageVolume {
    name: String,
}

impl CoverageVolume {
    /// Creates `mh-cov-<run_id>`.
    ///
    /// # Errors
    /// Fails when docker refuses to create the volume.
    pub async fn create(run_id: &str) -> anyhow::Result<Self> {
        let name = format!("mh-cov-{run_id}");
        docker(&["volume", "create", "--label", LABEL, &name]).await?;
        Ok(Self { name })
    }

    /// The Docker volume name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Copies the volume's contents into `dest` (created if missing) through a
    /// never-started helper container. Stop the SUT first so V8 has written
    /// its files.
    ///
    /// # Errors
    /// Fails when `dest` cannot be created or docker fails.
    pub async fn copy_to(&self, dest: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
        let helper = Container {
            name: format!("{}-copy", self.name),
        };
        let mount = format!("type=volume,source={},target={COVERAGE_DIR}", self.name);
        docker(&[
            "create",
            "--name",
            helper.name(),
            "--label",
            LABEL,
            "--mount",
            &mount,
            RELAY_IMAGE,
        ])
        .await?;
        let source = format!("{}:{COVERAGE_DIR}/.", helper.name());
        let dest = dest.to_str().context("coverage destination is not UTF-8")?;
        docker(&["cp", &source, dest]).await.map(drop)
    }
}

impl Drop for CoverageVolume {
    fn drop(&mut self) {
        remove_now(&["volume", "rm", "--force", &self.name]);
    }
}

/// An outbound relay forward: `relay:<relay_port>` → `<host>:<host_port>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Forward {
    /// Port the relay listens on inside the internal network.
    pub relay_port: u16,
    /// Port of the service on the host (bound to `0.0.0.0`).
    pub host_port: u16,
}

/// The relay container plus the host ports it publishes for the SUT.
#[derive(Debug)]
pub struct Relay {
    container: Container,
    published: BTreeMap<u16, u16>,
}

impl Relay {
    /// Starts `mh-relay-<run_id>` with the given outbound forwards and with one
    /// published loopback port per entry of `sut_ports`, forwarding to `sut:<port>`.
    ///
    /// # Errors
    /// Fails on a port listed twice or when docker fails.
    pub async fn start(
        network: &Network,
        run_id: &str,
        outbound: &[Forward],
        sut_ports: &[u16],
    ) -> anyhow::Result<Self> {
        let script = relay_script(outbound, sut_ports)?;
        let name = format!("mh-relay-{run_id}");
        let add_host = format!("{HOST_ALIAS}:host-gateway");
        let publish: Vec<String> = sut_ports
            .iter()
            .map(|p| format!("127.0.0.1::{p}"))
            .collect();
        let mut args = vec![
            "create",
            "--name",
            &name,
            "--label",
            LABEL,
            "--add-host",
            &add_host,
        ];
        for p in &publish {
            args.extend(["--publish", p.as_str()]);
        }
        args.extend(["--entrypoint", "sh", RELAY_IMAGE, "-c", &script]);
        docker(&args).await?;
        let container = Container { name };
        docker(&[
            "network",
            "connect",
            "--alias",
            "relay",
            network.name(),
            container.name(),
        ])
        .await?;
        docker(&["start", container.name()]).await?;

        let mut published = BTreeMap::new();
        for &port in sut_ports {
            let mapping = docker(&["port", container.name(), &format!("{port}/tcp")]).await?;
            published.insert(port, parse_published_port(&mapping)?);
        }
        Ok(Self {
            container,
            published,
        })
    }

    /// Host port (on `127.0.0.1`) that forwards to `sut:<sut_port>`.
    #[must_use]
    pub fn host_port(&self, sut_port: u16) -> Option<u16> {
        self.published.get(&sut_port).copied()
    }

    /// The relay container.
    #[must_use]
    pub fn container(&self) -> &Container {
        &self.container
    }

    /// Connection attempts the relay's listeners dropped since it started:
    /// `ListenDrops` of its network namespace, which counts every SYN or
    /// handshake ACK dropped because a listener's accept queue was full. The
    /// client of such a connection only retries after its retransmission
    /// timeout (1 s initially on Linux).
    ///
    /// # Errors
    /// Fails when the counters cannot be read.
    pub async fn listen_drops(&self) -> anyhow::Result<u64> {
        let output = self.container.exec(&["cat", "/proc/net/netstat"]).await?;
        if !output.status.success() {
            bail!(
                "reading the relay's /proc/net/netstat failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        parse_listen_drops(&String::from_utf8_lossy(&output.stdout))
    }
}

fn relay_script(outbound: &[Forward], sut_ports: &[u16]) -> anyhow::Result<String> {
    let mut listen: Vec<u16> = outbound.iter().map(|f| f.relay_port).collect();
    listen.extend_from_slice(sut_ports);
    let mut sorted = listen.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.len() != listen.len() {
        bail!("relay ports must be distinct: {listen:?}");
    }
    let mut script = String::new();
    for f in outbound {
        let _ = write!(
            script,
            "socat TCP-LISTEN:{},fork,reuseaddr,backlog={RELAY_BACKLOG} TCP:{HOST_ALIAS}:{} & ",
            f.relay_port, f.host_port
        );
    }
    for p in sut_ports {
        let _ = write!(
            script,
            "socat TCP-LISTEN:{p},fork,reuseaddr,backlog={RELAY_BACKLOG} TCP:sut:{p} & "
        );
    }
    script.push_str("wait");
    Ok(script)
}

fn parse_state(state: &str) -> anyhow::Result<Option<i64>> {
    match state.split_whitespace().collect::<Vec<_>>().as_slice() {
        ["true", _] => Ok(None),
        ["false", code] => code
            .parse()
            .map(Some)
            .with_context(|| format!("unexpected exit code in docker state: {state:?}")),
        _ => bail!("unexpected docker state output: {state:?}"),
    }
}

/// `ListenDrops` from the `TcpExt` lines of `/proc/net/netstat` (a header
/// line of names followed by a line of values).
fn parse_listen_drops(netstat: &str) -> anyhow::Result<u64> {
    let mut lines = netstat.lines().filter(|line| line.starts_with("TcpExt:"));
    let (Some(names), Some(values)) = (lines.next(), lines.next()) else {
        bail!("no TcpExt counters in /proc/net/netstat: {netstat:?}");
    };
    let value = names
        .split_whitespace()
        .zip(values.split_whitespace())
        .find_map(|(name, value)| (name == "ListenDrops").then_some(value))
        .context("no ListenDrops counter in /proc/net/netstat")?;
    value
        .parse()
        .with_context(|| format!("ListenDrops is not a number: {value:?}"))
}

fn parse_published_port(mapping: &str) -> anyhow::Result<u16> {
    mapping
        .lines()
        .find_map(|line| line.trim().rsplit_once(':'))
        .and_then(|(_, port)| port.parse().ok())
        .with_context(|| format!("unexpected docker port output: {mapping:?}"))
}

/// Starts `mh-redis-<run_id>` from [`REDIS_IMAGE`] on `network` only (alias
/// `redis`), publishing no port, without persistence, requiring
/// `requirepass` when given; returns once it answers `PING`. The harness
/// runs Redis itself, like the relay, instead of through testcontainers:
/// one resource kind, one cleanup path (labels, [`remove_stale`], drop
/// order), and the internal network that keeps it unreachable from the host.
///
/// # Errors
/// Fails when docker fails or Redis does not answer within 30 s.
pub async fn start_redis(
    network: &Network,
    run_id: &str,
    requirepass: Option<&str>,
) -> anyhow::Result<Container> {
    let name = format!("mh-redis-{run_id}");
    let mut args = vec![
        "run",
        "--detach",
        "--pull",
        "missing",
        "--name",
        &name,
        "--label",
        LABEL,
        "--network",
        network.name(),
        "--network-alias",
        "redis",
        REDIS_IMAGE,
        "redis-server",
        "--save",
        "",
        "--appendonly",
        "no",
    ];
    if let Some(password) = requirepass {
        args.extend(["--requirepass", password]);
    }
    let result = docker(&args).await;
    drop(args);
    // A container can exist even when `docker run` reports an error.
    let container = Container { name };
    result?;
    let mut ping = vec!["redis-cli", "--no-auth-warning"];
    if let Some(password) = requirepass {
        ping.extend(["-a", password]);
    }
    ping.push("ping");
    let deadline = std::time::Instant::now() + REDIS_BOOT_TIMEOUT;
    loop {
        let output = container.exec(&ping).await?;
        if String::from_utf8_lossy(&output.stdout).trim() == "PONG" {
            return Ok(container);
        }
        if std::time::Instant::now() >= deadline {
            bail!(
                "Redis did not answer PING within {REDIS_BOOT_TIMEOUT:?}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Starts `mh-sut-<run_id>` from `image` on `network` only (alias `sut`), detached,
/// with exactly the given environment. With `coverage`, the volume is mounted
/// at [`COVERAGE_DIR`] and `NODE_V8_COVERAGE` points there; stop the container
/// with [`Container::stop`] to have the files written.
///
/// # Errors
/// Fails when docker fails to start the container.
pub async fn start_sut(
    network: &Network,
    run_id: &str,
    image: &str,
    env: &BTreeMap<String, String>,
    coverage: Option<&CoverageVolume>,
) -> anyhow::Result<Container> {
    let name = format!("mh-sut-{run_id}");
    let mut env_args: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mount = coverage.map(|volume| {
        env_args.push(format!("NODE_V8_COVERAGE={COVERAGE_DIR}"));
        format!("type=volume,source={},target={COVERAGE_DIR}", volume.name())
    });
    let mut args = vec![
        "run",
        "--detach",
        "--pull",
        "never",
        "--name",
        &name,
        "--label",
        LABEL,
        "--network",
        network.name(),
        "--network-alias",
        "sut",
    ];
    for e in &env_args {
        args.extend(["--env", e.as_str()]);
    }
    if let Some(mount) = &mount {
        args.extend(["--mount", mount.as_str()]);
    }
    args.push(image);
    let result = docker(&args).await;
    // A container can exist even when `docker run` reports an error.
    let container = Container { name };
    result.map(|_| container)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_tag_is_the_short_reference_commit() {
        assert_eq!(
            JS_SUT_IMAGE,
            format!("mergeable-js-sut:{}", &REFERENCE_COMMIT[..7])
        );
    }

    #[test]
    fn start_time_is_read_from_resource_names() {
        let id = run_id();
        let started = started_at(&format!("mh-sut-{id}")).unwrap();
        assert!(started.elapsed().unwrap() < Duration::from_secs(5));
        assert_eq!(
            started_at(&format!("mh-cov-{id}-copy")),
            started_at(&format!("mh-relay-{id}"))
        );
        assert_eq!(
            started_at("mh-net-3e8-1-0"),
            Some(UNIX_EPOCH + Duration::from_nanos(0x3e8))
        );
        assert_eq!(started_at("unrelated"), None);
        assert_eq!(started_at("mh-sut-zzz-1-0"), None);
    }

    #[test]
    fn only_old_resources_are_stale() {
        let now = UNIX_EPOCH + Duration::from_secs(10_000);
        let minute = Duration::from_secs(60);
        let created = |secs_ago: u64| {
            let nanos = (now - Duration::from_secs(secs_ago))
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            format!("mh-sut-{nanos:x}-1-0")
        };
        assert!(is_stale(&created(61), now, minute));
        assert!(!is_stale(&created(59), now, minute));
        assert!(!is_stale("not-ours", now, minute));
    }

    #[test]
    fn run_ids_are_unique() {
        assert_ne!(run_id(), run_id());
    }

    #[test]
    fn relay_script_forwards_outbound_to_host_and_inbound_to_sut() {
        let script = relay_script(
            &[Forward {
                relay_port: 8080,
                host_port: 41000,
            }],
            &[3000],
        )
        .unwrap();
        assert_eq!(
            script,
            "socat TCP-LISTEN:8080,fork,reuseaddr,backlog=4096 TCP:host.docker.internal:41000 & \
             socat TCP-LISTEN:3000,fork,reuseaddr,backlog=4096 TCP:sut:3000 & wait"
        );
    }

    #[test]
    fn listen_drops_are_read_from_proc_net_netstat() {
        let netstat = "TcpExt: SyncookiesSent ListenOverflows ListenDrops TCPHPHits\n\
                       TcpExt: 0 3 4 9\n\
                       IpExt: InNoRoutes ListenDrops\n\
                       IpExt: 0 7\n";
        assert_eq!(parse_listen_drops(netstat).unwrap(), 4);
    }

    #[test]
    fn netstat_without_listen_drops_is_an_error() {
        assert!(parse_listen_drops("").is_err());
        assert!(parse_listen_drops("TcpExt: SyncookiesSent\nTcpExt: 0\n").is_err());
        assert!(parse_listen_drops("TcpExt: ListenDrops\nTcpExt: x\n").is_err());
    }

    #[test]
    fn relay_script_rejects_duplicate_ports() {
        let err = relay_script(
            &[Forward {
                relay_port: 3000,
                host_port: 1,
            }],
            &[3000],
        )
        .unwrap_err();
        assert!(err.to_string().contains("distinct"), "{err}");
    }

    #[test]
    fn error_messages_elide_env_values() {
        assert_eq!(
            describe(&["run", "--env", "PRIVATE_KEY=secret", "image"]),
            "run --env PRIVATE_KEY=… image"
        );
    }

    #[test]
    fn container_state_is_parsed() {
        assert_eq!(parse_state("true 0\n").unwrap(), None);
        assert_eq!(parse_state("false 137\n").unwrap(), Some(137));
        assert!(parse_state("").is_err());
        assert!(parse_state("false x").is_err());
    }

    #[test]
    fn published_port_is_parsed_from_docker_port_output() {
        assert_eq!(parse_published_port("127.0.0.1:49153\n").unwrap(), 49153);
        assert!(parse_published_port("").is_err());
    }
}
