//! The HTTP/1.1 server loop, with the connection lifetime rules of Node 20's `http.Server`.
//!
//! Source: `_http_server.js` of Node 20.20.2 as run in the test image (see
//! `docs/migration/proposals/connection-timeouts.md` and decision 5 with its amendment).
//!
//! - After each finished response, a connection with no read or write for 5000 + 1000 ms is
//!   closed (`resOnFinish` arms `socket.setTimeout`); no timer runs while a response is in flight.
//! - A tick every 30 s from listen expires connections whose head is incomplete 60 s after the
//!   message start, and requests whose body is incomplete 300 s after it. An expired connection
//!   gets `HTTP/1.1 408 Request Timeout` when no response is in flight (none started, or the
//!   previous one finished) and is closed; it is closed without a write while a response whose
//!   head is on the wire is unfinished.
//! - An unread request body is still read after the response (`req._dump()`), so the
//!   connection stays usable and the request timeout applies to it.
//! - A response that sets no `Connection` header gets Node's: `keep-alive` with
//!   `Keep-Alive: timeout=5` when the connection stays open, else `close`; on HTTP/1.0 it stays
//!   open only with a `Content-Length` or a request `TE` naming `chunked`.
//! - Header names are written in title case and `Date`, `Connection` and `Keep-Alive` follow the
//!   headers the app sets, with an implicit `Content-Length` or `Transfer-Encoding` last, as
//!   Node writes them; `ETag` and the lower-case names of a [`WriteHead`] response keep their
//!   case through hyper's header-case forwarding (`header_case`, decision 7 item 1).
//! - An HTTP/1.0 request gets an `HTTP/1.0` status line where Node writes `HTTP/1.1`: hyper
//!   sets it for an HTTP/1.0 peer and has no option against it (decision 6 item 1).
//!
//! hyper parses the requests; this module watches the bytes that pass through the socket, the
//! points where a request body and a response body end, and hyper's flushes: a response is
//! finished at the first flush after its body ended, since hyper flushes only with an empty write
//! buffer, so a 408 never overtakes response bytes hyper still holds. An expired connection is
//! closed by dropping hyper's connection future, which destroys the socket as Node does, whatever
//! hyper is doing at that moment.
//!
//! The 408 is written with one `try_write`, so it is cut or lost when the socket buffer is full.
//! Decision 6 item 3 rules this parity: Node's `socketOnError` calls `socket.write(response)`,
//! which tries the write at once and queues the rest, then `socket.destroy()`, whose `_destroy`
//! closes the handle at once. ASSUMPTION (unverified, from libuv's documented `uv_close`
//! behaviour, not measured): closing a stream cancels its queued writes, so Node too sends only
//! what fits at once. Both write the 408 only with no response bytes pending: Node after
//! `finish`, the port with hyper's write buffer empty.
//!
//! A message starts at its first byte. hyper reads ahead while a response is in flight, so the
//! next head can already be buffered when the previous message finishes: its start is then the
//! read that completed the previous request, or the first read after it. One case is later than
//! Node (decision 6 item 4): a partial head buffered that way and completed by later reads starts
//! at the first of those reads.

use std::collections::HashMap;
use std::convert::Infallible;
use std::future::poll_fn;
use std::io;
use std::net::Shutdown;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::header::{CONNECTION, CONTENT_LENGTH, DATE, ETAG, TE};
use axum::http::{
    Extensions, HeaderMap, HeaderName, HeaderValue, Method, Request, Response, Version,
};
use hyper::body::{Body as HttpBody, Frame, Incoming, SizeHint};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use socket2::SockRef;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio::time::Instant;
use tower::ServiceExt as _;

const TIMEOUT_RESPONSE: &[u8] = b"HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n";

/// Node's `Keep-Alive` header value: `keepAliveTimeout` (5000 ms) in whole seconds.
const KEEP_ALIVE: HeaderValue = HeaderValue::from_static("timeout=5");

/// Marks a response the connection writes as exactly these bytes, in place of hyper's
/// encoding, and then closes: Node's answer to a request its parser rejects (`socketOnError`),
/// which carries no `Date` and no length. Like the 408, it is written only while no response
/// bytes are pending; otherwise the connection closes without it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RawAnswer(pub &'static [u8]);

/// Node's `maxHeadersCount` default: Node keeps the first 2000 headers of a request and ignores
/// the rest; hyper answers 431 to a head with more headers than its limit (default 100).
const NODE_MAX_HEADERS_COUNT: usize = 2000;

/// Marks a response Node sends with `res.writeHead(status, headers)` and then `res.end(data)`,
/// its headers given as an object with lower-case names. Node writes those names as given; the
/// head is stored before the body, so Node sends no `Content-Length` but chunked encoding where
/// it is available (HTTP/1.1, or HTTP/1.0 with a `TE` naming `chunked`) and otherwise delimits
/// the body by the close. hyper sends no chunked encoding to HTTP/1.0, so there the port sends
/// the length (`docs/migration/proposals/webhook-http-edges.md`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct WriteHead;

/// Marks a response whose length is the implicit one of Node's `res.end(data)`, which Node sends
/// only where chunked encoding is available: always on HTTP/1.1, on HTTP/1.0 only when the
/// request's `TE` names `chunked`. Elsewhere the body is delimited by the close.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ImplicitLength;

/// The durations of the connection rules. `NODE` holds Node 20.20.2's defaults; tests inject
/// shorter ones.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// Idle time after a finished response (`keepAliveTimeout` 5000 ms plus Node's 1000 ms buffer).
    pub keep_alive: Duration,
    /// `headersTimeout`.
    pub headers: Duration,
    /// `requestTimeout`.
    pub request: Duration,
    /// `connectionsCheckingInterval`.
    pub check_interval: Duration,
}

impl Timeouts {
    /// Node 20.20.2's `http.Server` defaults.
    pub const NODE: Self = Self {
        keep_alive: Duration::from_secs(6),
        headers: Duration::from_secs(60),
        request: Duration::from_secs(300),
        check_interval: Duration::from_secs(30),
    };
}

/// How an expired connection ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expiry {
    /// Write the 408 answer, then close.
    Answer,
    /// Close without writing.
    Silent,
}

/// Where the response of the current message stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResponseState {
    /// The service has not answered yet.
    Pending,
    /// hyper holds the response: its head is on the wire, as Node's `headersSent`.
    Started,
    /// hyper has written all of it to the socket, as Node's `finish` event.
    Finished,
}

#[derive(Debug)]
enum Phase {
    /// No complete head yet: between messages or inside a partial head.
    Head,
    Request {
        body_complete: bool,
        response: ResponseState,
    },
}

/// What the rules need to know about one connection.
#[derive(Debug)]
struct State {
    /// Counts the request heads; the bodies report their ends with it, so a late report
    /// cannot touch a later message.
    message: u64,
    phase: Phase,
    /// First byte of the current message; the connection start for the first message.
    message_start: Option<Instant>,
    last_activity: Instant,
    /// The last read that brought bytes.
    last_read: Instant,
    /// The last read before the current request was seen complete: bytes of the next message
    /// that hyper had already buffered arrived with it.
    completing_read: Instant,
    /// The first read after the current request was seen complete: it can only bring bytes of
    /// the next message.
    read_after_request: Option<Instant>,
    /// A response has finished on this connection.
    served: bool,
    /// The message whose response body hyper has taken to the end but not yet written out.
    unflushed: Option<u64>,
    expiry: Option<Expiry>,
    /// The answer the app gave as a [`RawAnswer`]; the connection ends with it.
    rejection: Option<&'static [u8]>,
}

impl State {
    fn new(now: Instant) -> Self {
        Self {
            message: 0,
            phase: Phase::Head,
            message_start: Some(now),
            last_activity: now,
            last_read: now,
            completing_read: now,
            read_after_request: None,
            served: false,
            unflushed: None,
            expiry: None,
            rejection: None,
        }
    }

    fn read(&mut self, now: Instant) {
        self.last_activity = now;
        self.last_read = now;
        match self.phase {
            Phase::Head => {
                self.message_start.get_or_insert(now);
            }
            Phase::Request {
                body_complete: true,
                ..
            } => {
                self.read_after_request.get_or_insert(now);
            }
            Phase::Request { .. } => {}
        }
    }

    fn written(&mut self, now: Instant) {
        self.last_activity = now;
    }

    /// The message start is the first byte of the head, which hyper may have read while the
    /// previous message was in flight: without a read since, the head came with the read that
    /// completed the previous request.
    fn head_received(&mut self, body_complete: bool) -> u64 {
        let start = match self.phase {
            Phase::Head => self.message_start.unwrap_or(self.completing_read),
            Phase::Request { .. } => self.read_after_request.unwrap_or(self.last_read),
        };
        self.message_start = Some(start);
        self.read_after_request = None;
        self.phase = Phase::Request {
            body_complete,
            response: ResponseState::Pending,
        };
        if body_complete {
            self.completing_read = self.last_read;
        }
        self.message += 1;
        self.message
    }

    fn request_ended(&mut self, message: u64) {
        if message != self.message {
            return;
        }
        if let Phase::Request { body_complete, .. } = &mut self.phase
            && !*body_complete
        {
            *body_complete = true;
            self.completing_read = self.last_read;
        }
        self.finish_message();
    }

    fn response_started(&mut self, message: u64) {
        if let Phase::Request { response, .. } = &mut self.phase
            && message == self.message
        {
            *response = ResponseState::Started;
        }
    }

    fn response_body_ended(&mut self, message: u64) {
        if message == self.message {
            self.unflushed = Some(message);
        }
    }

    /// hyper flushes only once its write buffer is empty, so a response whose body has ended
    /// is on the socket at the next flush. Returns whether a response finished.
    fn flushed(&mut self, now: Instant) -> bool {
        let Some(message) = self.unflushed.take() else {
            return false;
        };
        if let Phase::Request { response, .. } = &mut self.phase
            && message == self.message
        {
            *response = ResponseState::Finished;
        }
        self.served = true;
        self.last_activity = now;
        self.finish_message();
        true
    }

    /// A message is done when its request is complete and its response finished; the next
    /// message starts at the next byte.
    fn finish_message(&mut self) {
        if matches!(
            self.phase,
            Phase::Request {
                body_complete: true,
                response: ResponseState::Finished
            }
        ) {
            self.phase = Phase::Head;
            self.message_start = self.read_after_request.take();
        }
    }

    /// When the idle rule closes the connection, if it applies: after a finished response and
    /// while no response is in flight.
    fn idle_deadline(&self, timeouts: &Timeouts) -> Option<Instant> {
        let in_flight = self.unflushed.is_some()
            || matches!(
                self.phase,
                Phase::Request {
                    response: ResponseState::Pending | ResponseState::Started,
                    ..
                }
            );
        (self.served && !in_flight).then(|| self.last_activity + timeouts.keep_alive)
    }

    fn expiry_due(&self, now: Instant, timeouts: &Timeouts) -> Option<Expiry> {
        let started = self.message_start?;
        match self.phase {
            Phase::Head => (now - started > timeouts.headers).then_some(Expiry::Answer),
            Phase::Request {
                body_complete: true,
                ..
            } => None,
            Phase::Request { response, .. } => (now - started > timeouts.request).then_some(
                if response == ResponseState::Started || self.unflushed.is_some() {
                    Expiry::Silent
                } else {
                    Expiry::Answer
                },
            ),
        }
    }
}

/// One connection as the tick and the connection task see it.
struct Connection {
    state: Mutex<State>,
    /// Signals that `state.expiry` or `state.rejection` was set: the connection ends.
    expired: Notify,
    /// Signals that the idle rule may have started to apply.
    idle: Notify,
    /// Signals every waiter that a response was written out.
    flush: Notify,
}

impl Connection {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn flushed(&self) {
        if self.state().flushed(Instant::now()) {
            self.idle.notify_one();
            self.flush.notify_waiters();
        }
    }

    /// Returns once hyper holds no unwritten bytes of an earlier response.
    async fn previous_response_flushed(&self) {
        loop {
            let flushed = self.flush.notified();
            tokio::pin!(flushed);
            flushed.as_mut().enable();
            if self.state().unflushed.is_none() {
                return;
            }
            flushed.await;
        }
    }

    fn reject(&self, answer: &'static [u8]) {
        self.state().rejection = Some(answer);
        self.expired.notify_one();
    }

    /// The bytes the connection writes before it closes, if any.
    fn last_words(&self) -> Option<&'static [u8]> {
        let state = self.state();
        match (state.rejection, state.expiry) {
            (Some(answer), _) => state.unflushed.is_none().then_some(answer),
            (None, Some(Expiry::Answer)) => Some(TIMEOUT_RESPONSE),
            (None, _) => None,
        }
    }
}

/// The socket hyper reads and writes; it feeds the rules. It works through `&TcpStream` so
/// the connection task can write to the same socket.
struct WatchedIo {
    stream: Arc<TcpStream>,
    connection: Arc<Connection>,
}

impl AsyncRead for WatchedIo {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        loop {
            ready!(self.stream.poll_read_ready(cx))?;
            match self.stream.try_read(buf.initialize_unfilled()) {
                Ok(read) => {
                    buf.advance(read);
                    if read > 0 {
                        self.connection.state().read(Instant::now());
                    }
                    return Poll::Ready(Ok(()));
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Poll::Ready(Err(error)),
            }
        }
    }
}

impl AsyncWrite for WatchedIo {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        loop {
            ready!(self.stream.poll_write_ready(cx))?;
            match self.stream.try_write(data) {
                Ok(written) => {
                    if written > 0 {
                        self.connection.state().written(Instant::now());
                    }
                    return Poll::Ready(Ok(written));
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Poll::Ready(Err(error)),
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.connection.flushed();
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(SockRef::from(&*self.stream).shutdown(Shutdown::Write))
    }
}

/// The request body handed to the router. When the router drops it unread, the rest is still
/// read, as Node's `req._dump()` does; hyper would otherwise close the connection.
struct TrackedBody {
    inner: Option<Incoming>,
    connection: Arc<Connection>,
    message: u64,
}

impl HttpBody for TrackedBody {
    type Data = Bytes;
    type Error = hyper::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, hyper::Error>>> {
        let this = &mut *self;
        let Some(inner) = this.inner.as_mut() else {
            return Poll::Ready(None);
        };
        let poll = Pin::new(inner).poll_frame(cx);
        if matches!(poll, Poll::Ready(None | Some(Err(_)))) {
            this.inner = None;
            this.connection.state().request_ended(this.message);
        }
        poll
    }

    fn is_end_stream(&self) -> bool {
        self.inner.as_ref().is_none_or(HttpBody::is_end_stream)
    }

    fn size_hint(&self) -> SizeHint {
        self.inner
            .as_ref()
            .map_or_else(|| SizeHint::with_exact(0), HttpBody::size_hint)
    }
}

impl Drop for TrackedBody {
    fn drop(&mut self) {
        if let Some(mut inner) = self.inner.take() {
            let connection = Arc::clone(&self.connection);
            let message = self.message;
            tokio::spawn(async move {
                while let Some(Ok(_)) = poll_fn(|cx| Pin::new(&mut inner).poll_frame(cx)).await {}
                connection.state().request_ended(message);
            });
        }
    }
}

/// The response body handed to hyper. Its end (or drop) marks the response for the next flush,
/// which finishes it: Node's `resOnFinish` runs once the response is written to the socket.
struct TrackedResponseBody {
    inner: Body,
    connection: Arc<Connection>,
    message: u64,
    /// Hides the length from hyper, which then sends the body chunked on HTTP/1.1 and delimits
    /// it by the close on HTTP/1.0.
    unsized_body: bool,
    finished: bool,
}

impl TrackedResponseBody {
    fn finish(&mut self) {
        if !self.finished {
            self.finished = true;
            self.connection.state().response_body_ended(self.message);
        }
    }
}

impl HttpBody for TrackedResponseBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let this = &mut *self;
        let poll = Pin::new(&mut this.inner).poll_frame(cx);
        if matches!(poll, Poll::Ready(None | Some(Err(_)))) || this.inner.is_end_stream() {
            this.finish();
        }
        poll
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        if self.unsized_body {
            SizeHint::default()
        } else {
            self.inner.size_hint()
        }
    }
}

impl Drop for TrackedResponseBody {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The service error that makes hyper drop the connection.
#[derive(Debug, Error)]
#[error("CONNECT requests are not answered")]
struct ConnectClosed;

type Registry = Arc<Mutex<HashMap<u64, Arc<Connection>>>>;

fn registry_lock(
    registry: &Mutex<HashMap<u64, Arc<Connection>>>,
) -> MutexGuard<'_, HashMap<u64, Arc<Connection>>> {
    registry.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Serves `router` on `listener` over HTTP/1.1 with Node's connection rules and never returns.
///
/// A `CONNECT` request ends its connection without an answer: Node's HTTP server destroys the
/// socket of a `CONNECT` when nothing listens for the `connect` event, and Probot does not.
/// A failed accept is handled as axum's `serve` handles it: connection errors are ignored,
/// others are logged before accepting again after a second.
pub async fn serve(listener: TcpListener, router: Router) -> Infallible {
    serve_with(listener, router, Timeouts::NODE).await
}

pub(crate) async fn serve_with(
    listener: TcpListener,
    router: Router,
    timeouts: Timeouts,
) -> Infallible {
    let registry = Registry::default();
    tokio::spawn(check_connections(Arc::clone(&registry), timeouts));
    let cases = Arc::new(HeaderCases {
        etag: etag_case().await,
        write_head: write_head_case().await,
    });
    let next_id = AtomicU64::new(0);
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                handle_accept_error(&error).await;
                continue;
            }
        };
        let id = next_id.fetch_add(1, Ordering::Relaxed);
        let connection = Arc::new(Connection {
            state: Mutex::new(State::new(Instant::now())),
            expired: Notify::new(),
            idle: Notify::new(),
            flush: Notify::new(),
        });
        registry_lock(&registry).insert(id, Arc::clone(&connection));
        let registry = Arc::clone(&registry);
        let router = router.clone();
        let cases = Arc::clone(&cases);
        tokio::spawn(async move {
            serve_connection(stream, router, connection, cases, timeouts).await;
            registry_lock(&registry).remove(&id);
        });
    }
}

/// hyper's record of the header name case `ETag` (decision 7 item 1).
async fn etag_case() -> Extensions {
    header_case(b"GET / HTTP/1.0\r\nETag: x\r\n\r\n").await
}

/// hyper's record of the lower-case names Probot's `writeHead` calls give (`content-type`,
/// `accept`), for [`WriteHead`] responses.
async fn write_head_case() -> Extensions {
    header_case(b"GET / HTTP/1.0\r\ncontent-type: x\r\naccept: x\r\n\r\n").await
}

/// hyper's record of the header name cases of `head`, which hyper keeps in a private type.
/// `http1::Builder::preserve_header_case` is documented to record the cases of a request's
/// header names in an extension and to "look for and use such an extension in any provided
/// `Response`" (hyper 1.13 `src/server/conn/http1.rs`); for names the extension does not
/// hold, the encoder still applies title case. Parsing one request with these names gives the
/// extension; `headers_are_written_in_nodes_case_and_order` fails if hyper stops honouring it.
async fn header_case(head: &'static [u8]) -> Extensions {
    let captured = Arc::new(Mutex::new(Extensions::new()));
    let slot = Arc::clone(&captured);
    let service = service_fn(move |request: Request<Incoming>| {
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = request.extensions().clone();
        async { Ok::<_, Infallible>(Response::new(Body::empty())) }
    });
    let request = OneRequest(head);
    let _ = http1::Builder::new()
        .preserve_header_case(true)
        .serve_connection(request, service)
        .await;
    std::mem::take(&mut *captured.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The header name cases the connection gives responses, as hyper records them.
struct HeaderCases {
    etag: Extensions,
    write_head: Extensions,
}

/// A connection that delivers one request and discards the answer.
struct OneRequest(&'static [u8]);

impl hyper::rt::Read for OneRequest {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        mut buf: hyper::rt::ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        let read = self.0.len().min(buf.remaining());
        buf.put_slice(&self.0[..read]);
        self.0 = &self.0[read..];
        Poll::Ready(Ok(()))
    }
}

impl hyper::rt::Write for OneRequest {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(data.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Node's `checkConnections`: every `check_interval` from the start, marks the connections
/// whose head or request is overdue.
async fn check_connections(registry: Registry, timeouts: Timeouts) {
    let mut tick = tokio::time::interval_at(
        Instant::now() + timeouts.check_interval,
        timeouts.check_interval,
    );
    loop {
        tick.tick().await;
        let now = Instant::now();
        let connections: Vec<Arc<Connection>> =
            registry_lock(&registry).values().cloned().collect();
        for connection in connections {
            let mut state = connection.state();
            if state.expiry.is_none() {
                state.expiry = state.expiry_due(now, &timeouts);
                if state.expiry.is_some() {
                    connection.expired.notify_one();
                }
            }
        }
    }
}

async fn serve_connection(
    stream: TcpStream,
    router: Router,
    connection: Arc<Connection>,
    cases: Arc<HeaderCases>,
    timeouts: Timeouts,
) {
    let stream = Arc::new(stream);
    let io = WatchedIo {
        stream: Arc::clone(&stream),
        connection: Arc::clone(&connection),
    };
    let service_connection = Arc::clone(&connection);
    let service_stream = Arc::clone(&stream);
    let service = service_fn(move |request: Request<Incoming>| {
        let router = router.clone();
        let connection = Arc::clone(&service_connection);
        let stream = Arc::clone(&service_stream);
        let cases = Arc::clone(&cases);
        async move {
            if request.method() == Method::CONNECT {
                return Err(ConnectClosed);
            }
            let (mut parts, body) = request.into_parts();
            parts.extensions.insert(Continue {
                connection: Arc::clone(&connection),
                stream,
                hyper_sends: hyper_sends_continue(parts.version, &parts.headers, &body),
            });
            let keep_alive = wants_keep_alive(parts.version, &parts.headers);
            let version = parts.version;
            let chunked_by_default = version != Version::HTTP_10 || accepts_chunked(&parts.headers);
            let message = connection.state().head_received(body.is_end_stream());
            let body = TrackedBody {
                inner: Some(body),
                connection: Arc::clone(&connection),
                message,
            };
            let request = Request::from_parts(parts, Body::new(body));
            let Ok(response) = router.oneshot(request).await;
            if let Some(&RawAnswer(answer)) = response.extensions().get::<RawAnswer>() {
                connection.reject(answer);
                // The connection ends with the answer; hyper gets no response.
                return std::future::pending().await;
            }
            let (mut parts, body) = response.into_parts();
            let implicit_length = parts.extensions.remove::<ImplicitLength>().is_some();
            let write_head = parts.extensions.remove::<WriteHead>().is_some();
            if implicit_length || write_head {
                // hyper writes the length from the body after the headers, where Node writes
                // an implicit one, or none. `HeaderMap::remove` swap-removes, moving the last
                // header into the removed one's place; the order holds because axum appends the
                // length last.
                parts.headers.remove(CONTENT_LENGTH);
            }
            if parts.headers.contains_key(ETAG) {
                parts.extensions.extend(cases.etag.clone());
            }
            if write_head {
                parts.extensions.extend(cases.write_head.clone());
            }
            let unsized_body = (implicit_length && !chunked_by_default)
                || (write_head && (version != Version::HTTP_10 || !chunked_by_default));
            set_date(&mut parts.headers);
            set_connection(keep_alive, chunked_by_default, &mut parts.headers);
            if version == Version::HTTP_10 {
                // hyper answers HTTP/1.0 in HTTP/1.0 anyway; given an HTTP/1.1 response it would
                // append `keep-alive` to a `Connection: close`.
                parts.version = Version::HTTP_10;
            }
            connection.state().response_started(message);
            let mut body = TrackedResponseBody {
                inner: body,
                connection,
                message,
                unsized_body,
                finished: false,
            };
            if body.is_end_stream() {
                body.finish();
            }
            Ok(Response::from_parts(parts, body))
        }
    });
    // Node writes header names as given, which for every header the app sends is title case.
    let hyper_connection = http1::Builder::new()
        .title_case_headers(true)
        .max_headers(NODE_MAX_HEADERS_COUNT)
        .serve_connection(TokioIo::new(io), service);
    tokio::pin!(hyper_connection);
    let mut idle_deadline = None;
    loop {
        tokio::select! {
            _ = hyper_connection.as_mut() => return,
            () = connection.expired.notified() => break,
            () = connection.idle.notified() => {
                idle_deadline = connection.state().idle_deadline(&timeouts);
            }
            () = sleep_until(idle_deadline) => {
                idle_deadline = connection.state().idle_deadline(&timeouts);
                if idle_deadline.is_some_and(|deadline| deadline <= Instant::now()) {
                    break;
                }
            }
        }
    }
    if let Some(answer) = connection.last_words() {
        let _ = stream.try_write(answer);
    }
}

/// Whether the request lets the connection stay open, as Node's parser reads it: HTTP/1.1
/// unless a `Connection` header lists `close`, HTTP/1.0 only when one lists `keep-alive`.
fn wants_keep_alive(version: Version, headers: &HeaderMap) -> bool {
    let tokens: Vec<&str> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .collect();
    let lists = |token: &str| tokens.iter().any(|t| t.eq_ignore_ascii_case(token));
    if lists("close") {
        return false;
    }
    version == Version::HTTP_11 || lists("keep-alive")
}

/// Node's `Date` header, after the headers the response sets, as `_storeHeader` places it;
/// hyper would write its own last. It reads the wall clock, not the injected `Clock`: Node's
/// `utcDate` uses the `Date` of `primordials`, which the harness's fake timers leave alone
/// (measured, decision 7 item 2: the JS SUT run with `MERGEABLE_TEST_NOW=2020-01-02T03:04:05Z`
/// sent the current date).
fn set_date(headers: &mut HeaderMap) {
    if headers.contains_key(DATE) {
        return;
    }
    let printer = jiff::fmt::rfc2822::DateTimePrinter::new();
    if let Ok(date) = printer.timestamp_to_rfc9110_string(&jiff::Timestamp::now())
        && let Ok(value) = HeaderValue::from_str(&date)
    {
        headers.insert(DATE, value);
    }
}

/// Node's `useChunkedEncodingByDefault` for an HTTP/1.0 request (`ServerResponse`): its `TE`
/// matches `chunkExpression`, `/(?:^|\W)chunked(?:$|\W)/i`.
fn accepts_chunked(headers: &HeaderMap) -> bool {
    names_word(headers, &TE, b"chunked")
}

/// Whether a value of the header `name` matches `/(?:^|\W)<word>(?:$|\W)/i`, as Node tests its
/// expressions. Node joins repeated headers with `, `, so testing each value is the same.
pub(crate) fn names_word(headers: &HeaderMap, name: &HeaderName, word: &[u8]) -> bool {
    let word_byte =
        |byte: Option<&u8>| byte.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    headers.get_all(name).iter().any(|value| {
        let bytes = value.as_bytes();
        (0..(bytes.len() + 1).saturating_sub(word.len())).any(|at| {
            bytes[at..at + word.len()].eq_ignore_ascii_case(word)
                && !word_byte(at.checked_sub(1).and_then(|before| bytes.get(before)))
                && !word_byte(bytes.get(at + word.len()))
        })
    })
}

/// Starts reading a request body at once: hyper answers `Expect: 100-continue` with
/// `100 Continue` when the body is first read (`Reading::Continue` in
/// `hyper-1.13.0/src/proto/h1/conn.rs`), where Node writes it before the app sees the request.
/// hyper does so only for a request with a body whose `Expect` is exactly `100-continue`.
///
/// The first read only asks hyper for the body; hyper's connection task, which runs the app,
/// writes the `100 Continue` on its next turn, when it reads before it polls the app again. The
/// yield gives it that turn before the app can answer, which would end the `Continue` state.
/// This rests on the order of hyper's dispatcher loop (`poll_read` before `poll_write` in
/// `hyper-1.13.0/src/proto/h1/dispatch.rs`), which no API promises;
/// `app::tests::expect_100_continue_is_answered_before_the_response_like_node` fails if it
/// changes.
pub(crate) async fn start_reading(mut body: Body) -> Body {
    let first = poll_fn(|cx| Poll::Ready(Pin::new(&mut body).poll_frame(cx))).await;
    tokio::task::yield_now().await;
    match first {
        Poll::Ready(Some(first)) => Body::new(Prefixed {
            first: Some(first),
            rest: body,
        }),
        Poll::Ready(None) | Poll::Pending => body,
    }
}

const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";

/// Sends a request's `100 Continue` (Node's `writeContinue`). The connection puts it in the
/// extensions of every request; requests that reach the app without it (in tests) get hyper's.
#[derive(Clone)]
pub(crate) struct Continue {
    connection: Arc<Connection>,
    stream: Arc<TcpStream>,
    /// hyper writes the line itself when the body is first read: for HTTP/1.1 with a body and a
    /// last `Expect` value of exactly `100-continue` (`role.rs:328-333`, `conn.rs:308-318` of
    /// hyper 1.13).
    hyper_sends: bool,
}

impl Continue {
    /// Writes `HTTP/1.1 100 Continue` once, before the response, and returns the body.
    ///
    /// Where hyper sends the line, the body is read at once ([`start_reading`]). Otherwise the
    /// line is written here after the previous response is written out, as Node queues a
    /// pipelined request's `writeContinue` behind it. hyper writes nothing for this request
    /// until the app answers, so nothing overtakes the line. It is no response start: the
    /// request timeout still answers 408.
    pub(crate) async fn send(&self, body: Body) -> Body {
        if self.hyper_sends {
            return start_reading(body).await;
        }
        self.connection.previous_response_flushed().await;
        let mut written = 0;
        while written < CONTINUE.len() {
            if self.stream.writable().await.is_err() {
                break;
            }
            match self.stream.try_write(&CONTINUE[written..]) {
                Ok(count) => written += count,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }
        body
    }
}

/// Whether hyper answers this request's `Expect` with `100 Continue` by itself.
fn hyper_sends_continue(version: Version, headers: &HeaderMap, body: &Incoming) -> bool {
    version == Version::HTTP_11
        && !body.is_end_stream()
        && headers
            .get_all(axum::http::header::EXPECT)
            .iter()
            .next_back()
            .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"100-continue"))
}

/// A body whose first frame was already read.
struct Prefixed {
    first: Option<Result<Frame<Bytes>, axum::Error>>,
    rest: Body,
}

impl HttpBody for Prefixed {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        match self.first.take() {
            Some(first) => Poll::Ready(Some(first)),
            None => Pin::new(&mut self.rest).poll_frame(cx),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.first.is_none() && self.rest.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        let first = self
            .first
            .as_ref()
            .and_then(|first| first.as_ref().ok())
            .and_then(Frame::data_ref)
            .map_or(0, |data| data.len() as u64);
        let rest = self.rest.size_hint();
        let mut hint = SizeHint::new();
        hint.set_lower(rest.lower() + first);
        if let Some(upper) = rest.upper() {
            hint.set_upper(upper + first);
        }
        hint
    }
}

/// Node's `Connection` header (`_http_outgoing.js` `_storeHeader`, measured in
/// mergeable-js-sut:6f55264, decision 6 item 2): a response that sets none gets `keep-alive`
/// and `Keep-Alive: timeout=5` when the connection stays open, else `close`. It stays open
/// when the request lets it and the response can be delimited: it has a `Content-Length`
/// header, or chunked encoding is available (HTTP/1.1, or HTTP/1.0 with a `TE` naming it).
fn set_connection(keep_alive: bool, chunked_by_default: bool, headers: &mut HeaderMap) {
    if headers.contains_key(CONNECTION) {
        return;
    }
    let delimited = chunked_by_default || headers.contains_key(CONTENT_LENGTH);
    if keep_alive && delimited {
        headers.insert(CONNECTION, HeaderValue::from_static("keep-alive"));
        headers.insert(HeaderName::from_static("keep-alive"), KEEP_ALIVE);
    } else {
        headers.insert(CONNECTION, HeaderValue::from_static("close"));
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

async fn handle_accept_error(error: &io::Error) {
    if is_connection_error(error) {
        return;
    }
    tracing::error!("accept error: {error}");
    tokio::time::sleep(Duration::from_secs(1)).await;
}

fn is_connection_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use std::convert::Infallible;

    use axum::Router;
    use axum::body::{Body, Bytes};
    use axum::http::StatusCode;
    use axum::routing::{any, get, post};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpStream;
    use tokio::time::Instant;

    use super::{Expiry, State, Timeouts, is_connection_error, serve_with};

    const SHORT: Timeouts = Timeouts {
        keep_alive: Duration::from_millis(300),
        headers: Duration::from_millis(400),
        request: Duration::from_millis(400),
        check_interval: Duration::from_millis(100),
    };
    const SLOW_HANDLER: Duration = Duration::from_millis(700);
    const TIMEOUT_408: &str = "HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n";
    const GET_PING: &str = "GET /ping HTTP/1.1\r\nHost: a\r\n\r\n";
    /// More than the socket buffers of both ends hold, so hyper keeps part of it.
    const BIG: usize = 32 << 20;

    fn routes() -> Router {
        Router::new()
            .route("/ping", get(|| async { "PONG" }))
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(SLOW_HANDLER).await;
                    "slow"
                }),
            )
            .route(
                "/echo",
                post(|body: Bytes| async move { body.len().to_string() }),
            )
            .route(
                "/stream-slow",
                get(|| async {
                    Body::from_stream(futures_util::stream::unfold(0, |sent| async move {
                        if sent == 2 {
                            return None;
                        }
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        Some((Ok::<_, Infallible>(Bytes::from("chunk;")), sent + 1))
                    }))
                }),
            )
            .route(
                "/stream-stalled",
                any(|| async {
                    Body::from_stream(futures_util::stream::unfold(0, |sent| async move {
                        if sent > 0 {
                            tokio::time::sleep(Duration::from_secs(30)).await;
                        }
                        Some((Ok::<_, Infallible>(Bytes::from("first;")), sent + 1))
                    }))
                }),
            )
            .route(
                "/flood",
                any(|| async {
                    Body::from_stream(futures_util::stream::unfold((), |()| async {
                        Some((Ok::<_, Infallible>(Bytes::from(vec![b'x'; 65_536])), ()))
                    }))
                }),
            )
            .route("/big", any(|| async { vec![b'x'; BIG] }))
            .route(
                "/continue",
                any(|request: axum::extract::Request| async move {
                    let answer = request.extensions().get::<super::Continue>().cloned();
                    let _body = answer.unwrap().send(request.into_body()).await;
                    "continued"
                }),
            )
            .route(
                "/unsized",
                get(|| async {
                    Body::from_stream(futures_util::stream::iter([Ok::<_, Infallible>(
                        Bytes::from("unsized"),
                    )]))
                }),
            )
            .route(
                "/own-close",
                get(|| async { ([(axum::http::header::CONNECTION, "close")], "own") }),
            )
            .fallback(|| async { (StatusCode::NOT_FOUND, "nf") })
    }

    async fn connect() -> TcpStream {
        connect_with(SHORT).await
    }

    async fn connect_with(timeouts: Timeouts) -> TcpStream {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(serve_with(listener, routes(), timeouts));
        TcpStream::connect(address).await.unwrap()
    }

    /// Reads until the server closes the connection; panics when it stays open for 3 s.
    async fn read_to_close(stream: &mut TcpStream) -> (String, Duration) {
        let started = Instant::now();
        let mut bytes = Vec::new();
        tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut bytes))
            .await
            .expect("the server closes the connection")
            .unwrap();
        (String::from_utf8(bytes).unwrap(), started.elapsed())
    }

    /// Reads until the server closes the connection. A client that keeps writing can get a
    /// reset after the data and the close, as with Node, so a read error ends the read like EOF.
    async fn read_while_the_client_writes(read_half: &mut tokio::net::tcp::ReadHalf<'_>) -> String {
        let mut bytes = Vec::new();
        let mut chunk = [0; 512];
        loop {
            let read = tokio::time::timeout(Duration::from_secs(3), read_half.read(&mut chunk))
                .await
                .expect("the server closes the connection");
            match read {
                Ok(read) if read > 0 => bytes.extend_from_slice(&chunk[..read]),
                _ => break,
            }
        }
        String::from_utf8(bytes).unwrap()
    }

    async fn read_until(stream: &mut TcpStream, needle: &str) -> String {
        let mut seen = String::new();
        let mut chunk = [0; 512];
        while !seen.contains(needle) {
            let read = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut chunk))
                .await
                .expect("the needle arrives")
                .unwrap();
            assert_ne!(read, 0, "closed before {needle:?}: {seen:?}");
            seen.push_str(&String::from_utf8_lossy(&chunk[..read]));
        }
        seen
    }

    fn assert_between(elapsed: Duration, low: Duration, high: Duration) {
        assert!(
            elapsed >= low && elapsed < high,
            "{elapsed:?} not in {low:?}..{high:?}"
        );
    }

    /// The head of the response to `request`, lowercased, and how many responses the connection
    /// gave when a closing `GET /ping` follows on it: 2 when it stayed open, 1 when it closed.
    async fn head_of(request: &str) -> (String, usize) {
        let mut stream = connect().await;
        stream
            .write_all(
                format!("{request}GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
        let (response, _) = read_to_close(&mut stream).await;
        let response = response.to_ascii_lowercase();
        let (head, _) = response.split_once("\r\n\r\n").unwrap();
        (format!("{head}\r\n"), response.matches("http/1.").count())
    }

    #[tokio::test]
    async fn a_100_continue_waits_while_a_response_is_unflushed() {
        let connection = std::sync::Arc::new(super::Connection {
            state: std::sync::Mutex::new(State::new(Instant::now())),
            expired: tokio::sync::Notify::new(),
            idle: tokio::sync::Notify::new(),
            flush: tokio::sync::Notify::new(),
        });
        connection.state().unflushed = Some(1);
        let waiting = tokio::spawn({
            let connection = std::sync::Arc::clone(&connection);
            async move { connection.previous_response_flushed().await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !waiting.is_finished(),
            "pending while hyper holds unwritten bytes"
        );
        connection.flushed();
        tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .expect("completes once the flush is signalled")
            .unwrap();
        // Nothing unflushed: no wait at all.
        tokio::time::timeout(
            Duration::from_millis(100),
            connection.previous_response_flushed(),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_pipelined_100_continue_waits_for_the_previous_response() {
        let mut stream = connect().await;
        stream
            .write_all(
                b"GET /big HTTP/1.1\r\nHost: a\r\n\r\n\
                  GET /continue HTTP/1.1\r\nHost: a\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        // The socket buffers fill while the big answer is unread, so hyper still holds part of it.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let (response, _) = read_to_close(&mut stream).await;
        let (_, rest) = response.split_once("\r\n\r\n").unwrap();
        let after_big = rest.trim_start_matches('x');
        assert_eq!(rest.len() - after_big.len(), BIG);
        assert!(
            after_big.starts_with("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\n"),
            "{}",
            &after_big[..after_big.len().min(80)]
        );
        assert!(after_big.ends_with("continued"));
    }

    #[tokio::test]
    async fn a_100_continue_does_not_stop_the_408() {
        // Node's writeContinue sets no `_headerSent`, so the expired request still gets the 408.
        let mut stream = connect().await;
        stream
            .write_all(
                b"POST /echo HTTP/1.1\r\nHost: a\r\nExpect: 100-continue\r\nContent-Length: 10\r\n\r\n",
            )
            .await
            .unwrap();
        let (response, _) = read_to_close(&mut stream).await;
        assert_eq!(
            response,
            format!("HTTP/1.1 100 Continue\r\n\r\n{TIMEOUT_408}")
        );
    }

    #[tokio::test]
    async fn keep_alive_responses_carry_nodes_connection_and_keep_alive_headers() {
        for request in [
            "GET /ping HTTP/1.1\r\nHost: a\r\n\r\n",
            "GET /missing HTTP/1.1\r\nHost: a\r\n\r\n",
            "HEAD /ping HTTP/1.1\r\nHost: a\r\n\r\n",
            "GET /unsized HTTP/1.1\r\nHost: a\r\n\r\n",
            "GET /ping HTTP/1.1\r\nHost: a\r\nConnection: Keep-Alive\r\n\r\n",
            "GET /ping HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
        ] {
            let (head, answered) = head_of(request).await;
            assert!(
                head.contains("\r\nconnection: keep-alive\r\n"),
                "{request}: {head}"
            );
            assert!(
                head.contains("\r\nkeep-alive: timeout=5\r\n"),
                "{request}: {head}"
            );
            assert_eq!(head.matches("connection:").count(), 1, "{request}: {head}");
            assert_eq!(answered, 2, "{request}: the connection stays open");
        }
    }

    #[tokio::test]
    async fn closing_responses_say_connection_close_like_node() {
        for request in [
            "GET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
            "GET /missing HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
            "GET /ping HTTP/1.0\r\n\r\n",
            "GET /unsized HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
        ] {
            let (head, answered) = head_of(request).await;
            assert!(
                head.contains("\r\nconnection: close\r\n"),
                "{request}: {head}"
            );
            assert!(!head.contains("keep-alive"), "{request}: {head}");
            assert_eq!(head.matches("connection:").count(), 1, "{request}: {head}");
            assert_eq!(answered, 1, "{request}: the connection is closed");
        }
    }

    #[tokio::test]
    async fn a_response_that_sets_connection_keeps_it() {
        let (head, answered) = head_of("GET /own-close HTTP/1.1\r\nHost: a\r\n\r\n").await;
        assert!(head.contains("\r\nconnection: close\r\n"), "{head}");
        assert!(!head.contains("keep-alive"), "{head}");
        assert_eq!(head.matches("connection:").count(), 1, "{head}");
        assert_eq!(answered, 1);
    }

    #[test]
    fn the_date_is_an_http_date() {
        let mut headers = axum::http::HeaderMap::new();
        super::set_date(&mut headers);
        let date = headers[axum::http::header::DATE].to_str().unwrap();
        assert_eq!(date.len(), 29, "{date}");
        assert_eq!(&date[3..5], ", ", "{date}");
        assert!(date.ends_with(" GMT"), "{date}");
    }

    #[test]
    fn the_defaults_are_node_20_20_2s() {
        let node = Timeouts::NODE;
        assert_eq!(node.keep_alive, Duration::from_secs(5 + 1));
        assert_eq!(node.headers, Duration::from_secs(60));
        assert_eq!(node.request, Duration::from_secs(300));
        assert_eq!(node.check_interval, Duration::from_secs(30));
    }

    #[tokio::test]
    async fn an_idle_keep_alive_connection_is_closed_after_the_keep_alive_time() {
        let mut stream = connect().await;
        stream.write_all(GET_PING.as_bytes()).await.unwrap();
        let (response, elapsed) = read_to_close(&mut stream).await;
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        assert!(response.ends_with("\r\n\r\nPONG"), "{response}");
        assert_eq!(response.matches("HTTP/1.1").count(), 1, "{response}");
        assert_between(
            elapsed,
            Duration::from_millis(250),
            Duration::from_millis(1500),
        );
    }

    #[tokio::test]
    async fn a_handler_longer_than_the_keep_alive_time_is_not_cut() {
        let mut stream = connect().await;
        stream
            .write_all(b"GET /slow HTTP/1.1\r\nHost: a\r\n\r\n")
            .await
            .unwrap();
        let (response, elapsed) = read_to_close(&mut stream).await;
        assert!(response.ends_with("\r\n\r\nslow"), "{response}");
        assert_between(
            elapsed,
            SLOW_HANDLER + Duration::from_millis(250),
            Duration::from_secs(3),
        );
    }

    #[tokio::test]
    async fn a_partial_head_after_a_response_is_closed_without_an_answer() {
        let mut stream = connect().await;
        stream.write_all(GET_PING.as_bytes()).await.unwrap();
        read_until(&mut stream, "PONG").await;
        stream.write_all(b"GET /pi").await.unwrap();
        let (rest, _) = read_to_close(&mut stream).await;
        assert_eq!(rest, "");
    }

    #[tokio::test]
    async fn a_silent_connection_gets_the_408_answer() {
        let mut stream = connect().await;
        let (response, elapsed) = read_to_close(&mut stream).await;
        assert_eq!(response, TIMEOUT_408);
        assert_between(
            elapsed,
            Duration::from_millis(300),
            Duration::from_millis(1200),
        );
    }

    #[tokio::test]
    async fn a_trickled_head_gets_the_408_answer() {
        let mut stream = connect().await;
        let (mut read_half, mut write_half) = stream.split();
        let trickle = async {
            for byte in b"GET /ping HTTP/1.1\r\nHost: a\r\nX-Slow: aaaaaaaaaaaaaaaa".chunks(1) {
                if write_half.write_all(byte).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
        };
        let read = read_while_the_client_writes(&mut read_half);
        let ((), response) = tokio::join!(trickle, read);
        assert_eq!(response, TIMEOUT_408);
    }

    #[tokio::test]
    async fn a_trickled_second_head_gets_the_408_answer_after_the_first_response() {
        let mut stream = connect().await;
        stream.write_all(GET_PING.as_bytes()).await.unwrap();
        read_until(&mut stream, "PONG").await;
        let (mut read_half, mut write_half) = stream.split();
        let trickle = async {
            for byte in b"GET /ping HTTP/1.1\r\nHost: a\r\nX-Slow: aaaaaaaaaaaaaaaa".chunks(1) {
                if write_half.write_all(byte).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
        };
        let read = read_while_the_client_writes(&mut read_half);
        let ((), rest) = tokio::join!(trickle, read);
        assert_eq!(rest, TIMEOUT_408);
    }

    #[tokio::test]
    async fn an_incomplete_request_without_a_response_gets_the_408_answer() {
        let mut stream = connect().await;
        stream
            .write_all(b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\nx")
            .await
            .unwrap();
        let (response, elapsed) = read_to_close(&mut stream).await;
        assert_eq!(response, TIMEOUT_408);
        assert_between(
            elapsed,
            Duration::from_millis(300),
            Duration::from_millis(1200),
        );
    }

    #[tokio::test]
    async fn a_trickled_request_after_a_finished_response_gets_the_408_answer() {
        let mut stream = connect().await;
        stream
            .write_all(b"POST /nope HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\nx")
            .await
            .unwrap();
        let first = read_until(&mut stream, "nf").await;
        assert!(first.starts_with("HTTP/1.1 404 Not Found\r\n"), "{first}");
        let (mut read_half, mut write_half) = stream.split();
        let trickle = async {
            for _ in 0..12 {
                if write_half.write_all(b"y").await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        };
        let read = read_while_the_client_writes(&mut read_half);
        let ((), rest) = tokio::join!(trickle, read);
        assert_eq!(rest, TIMEOUT_408);
    }

    #[tokio::test]
    async fn a_stalled_request_after_a_finished_response_is_closed_by_the_idle_rule() {
        let mut stream = connect().await;
        stream
            .write_all(b"POST /nope HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\nx")
            .await
            .unwrap();
        read_until(&mut stream, "nf").await;
        let (rest, elapsed) = read_to_close(&mut stream).await;
        assert_eq!(rest, "");
        assert_between(
            elapsed,
            Duration::from_millis(250),
            Duration::from_millis(1000),
        );
    }

    #[tokio::test]
    async fn an_incomplete_request_during_an_unfinished_response_is_closed_without_writing() {
        let mut stream = connect().await;
        stream
            .write_all(b"POST /stream-stalled HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\nx")
            .await
            .unwrap();
        read_until(&mut stream, "first;").await;
        let (rest, elapsed) = read_to_close(&mut stream).await;
        assert!(!rest.contains("408"), "{rest}");
        assert_between(
            elapsed,
            Duration::from_millis(200),
            Duration::from_millis(1500),
        );
    }

    #[tokio::test]
    async fn the_idle_rule_closes_a_connection_that_hyper_is_still_draining() {
        let mut stream = connect_with(Timeouts {
            request: Duration::from_secs(30),
            ..SHORT
        })
        .await;
        stream
            .write_all(b"POST /nope HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\nx")
            .await
            .unwrap();
        read_until(&mut stream, "nf").await;
        let (rest, elapsed) = read_to_close(&mut stream).await;
        assert_eq!(rest, "");
        assert_between(
            elapsed,
            Duration::from_millis(250),
            Duration::from_millis(1500),
        );
    }

    #[tokio::test]
    async fn a_response_body_longer_than_the_keep_alive_time_is_not_cut() {
        let mut stream = connect().await;
        stream
            .write_all(b"GET /stream-slow HTTP/1.1\r\nHost: a\r\n\r\n")
            .await
            .unwrap();
        let (response, elapsed) = read_to_close(&mut stream).await;
        assert!(response.contains("6\r\nchunk;\r\n"), "{response}");
        assert_eq!(response.matches("chunk;").count(), 2, "{response}");
        assert!(response.ends_with("0\r\n\r\n"), "{response}");
        assert_between(elapsed, Duration::from_millis(1250), Duration::from_secs(3));
    }

    #[tokio::test]
    async fn a_response_hyper_has_not_written_yet_is_not_cut_by_the_idle_rule() {
        let mut stream = connect().await;
        stream
            .write_all(b"GET /big HTTP/1.1\r\nHost: a\r\n\r\n")
            .await
            .unwrap();
        tokio::time::sleep(SHORT.keep_alive * 3).await;
        let (response, _) = read_to_close(&mut stream).await;
        let (_, body) = response.split_once("\r\n\r\n").unwrap();
        assert_eq!(body.len(), BIG);
    }

    #[tokio::test]
    async fn a_writer_stalled_on_a_client_that_does_not_read_is_closed_at_the_request_timeout() {
        let mut stream = connect().await;
        stream
            .write_all(b"POST /flood HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\nx")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await;
        let mut buffer = vec![0; 1 << 20];
        let drain =
            async { while matches!(stream.read(&mut buffer).await, Ok(read) if read > 0) {} };
        tokio::time::timeout(Duration::from_secs(3), drain)
            .await
            .expect("the server stops writing to the connection");
    }

    #[test]
    fn a_response_is_finished_once_hyper_has_written_it_out() {
        let start = Instant::now();
        let overdue = start + SHORT.request * 2;
        let mut state = State::new(start);
        let message = state.head_received(false);
        state.response_started(message);
        state.response_body_ended(message);
        assert_eq!(state.expiry_due(overdue, &SHORT), Some(Expiry::Silent));
        assert_eq!(state.idle_deadline(&SHORT), None);
        assert!(state.flushed(start));
        assert_eq!(state.expiry_due(overdue, &SHORT), Some(Expiry::Answer));
        assert_eq!(state.idle_deadline(&SHORT), Some(start + SHORT.keep_alive));
    }

    #[tokio::test]
    async fn a_pipelined_request_with_a_stalled_body_gets_the_408_answer() {
        let mut stream = connect().await;
        stream
            .write_all(
                b"GET /ping HTTP/1.1\r\nHost: a\r\n\r\n\
                  POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\nx",
            )
            .await
            .unwrap();
        let (response, _) = read_to_close(&mut stream).await;
        let (first, rest) = response.split_once("PONG").expect("the first response");
        assert!(first.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        assert_eq!(rest, TIMEOUT_408);
    }

    #[tokio::test]
    async fn a_late_drain_of_an_unread_body_does_not_complete_the_next_request() {
        let mut stream = connect().await;
        stream
            .write_all(
                b"POST /nope HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\nab\
                  POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\nx",
            )
            .await
            .unwrap();
        let (response, _) = read_to_close(&mut stream).await;
        let (first, rest) = response.split_once("nf").expect("the first response");
        assert!(
            first.starts_with("HTTP/1.1 404 Not Found\r\n"),
            "{response}"
        );
        assert_eq!(rest, TIMEOUT_408);
    }

    #[tokio::test]
    async fn a_pipelined_request_starts_at_its_first_byte_not_after_the_previous_response() {
        let mut stream = connect().await;
        stream
            .write_all(
                b"GET /slow HTTP/1.1\r\nHost: a\r\n\r\n\
                  POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\nx",
            )
            .await
            .unwrap();
        let (response, elapsed) = read_to_close(&mut stream).await;
        assert!(
            response.ends_with(&format!("slow{TIMEOUT_408}")),
            "{response}"
        );
        // The request timeout counts from the write, so the 408 follows the slow response at
        // the next tick (100 ms) instead of a whole request timeout (400 ms) later.
        assert_between(
            elapsed,
            SLOW_HANDLER,
            SLOW_HANDLER + Duration::from_millis(300),
        );
    }

    #[tokio::test]
    async fn an_unread_request_body_is_still_read_after_the_response() {
        let mut stream = connect().await;
        stream
            .write_all(b"POST /nope HTTP/1.1\r\nHost: a\r\nContent-Length: 6\r\n\r\nab")
            .await
            .unwrap();
        read_until(&mut stream, "nf").await;
        stream
            .write_all(b"cdefGET /ping HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let (rest, _) = read_to_close(&mut stream).await;
        assert!(
            rest.starts_with("HTTP/1.1 200 OK\r\n"),
            "the connection stays usable: {rest}"
        );
        assert!(rest.ends_with("PONG"), "{rest}");
    }

    #[test]
    fn only_accept_errors_that_are_not_connection_errors_are_logged() {
        use std::io::{Error, ErrorKind};

        for kind in [
            ErrorKind::ConnectionRefused,
            ErrorKind::ConnectionAborted,
            ErrorKind::ConnectionReset,
        ] {
            assert!(is_connection_error(&Error::from(kind)), "{kind:?}");
        }
        for kind in [
            ErrorKind::Other,
            ErrorKind::PermissionDenied,
            ErrorKind::OutOfMemory,
        ] {
            assert!(!is_connection_error(&Error::from(kind)), "{kind:?}");
        }
    }
}
