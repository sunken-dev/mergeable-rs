# Rate-limit endpoint edges

Status: ruled by the gatekeeper (decision 9, `docs/migration/divergence-decisions.md`). Items 2 (binary `/rate_limit` body) and 3 (throttle group key) were rejected and are implemented as in JS, so they have no entry. Item 6 (an empty OS trust store) is part of the CA trust entry, `proposals/ca-trust.md`.

## Measured (basis of decision 9)
In `mergeable-js-sut:6f55264` (`--network none`; a dummy interface that drops SYNs for the connect timeouts), through `@octokit/request` and Probot 13.0.2's endpoint:
- `/github-ratelimit/%zz`: finalhandler's 400 page. With `NODE_ENV=production` its `<pre>` holds `Bad Request`; with `NODE_ENV` unset it holds the escaped `URIError` stack (express's message line, then frames with file paths and line numbers).
- A 2xx `/rate_limit` body with a binary content type: Octokit reads an `ArrayBuffer`, and the endpoint answers `installation error: Cannot read properties of undefined (reading 'core')`.
- Throttle group key: Probot passes `String(installationId)` of the raw parameter (`octokit/get-authenticated-octokit.js:26`), so `1e3` and `1000` are separate groups, while auth-app's `Number()` gives them one token.
- `Number("abc")` is `NaN`, so auth-app throws inside `probot.auth` and the endpoint answers the JSON string ``invalid parameter `installationId` `` without a request; `-1` is accepted and gets a token.
- Transport failures (undici, Node 20 fetch):
  - refused: one address (an IP literal or a name with one address) gives `connect ECONNREFUSED <ip>:<port>`; several addresses give `""` (`AggregateError`);
  - connect timeout: `Connect Timeout Error (attempted address: <hostname>:<port>, timeout: 10000ms)` for one address, `(attempted addresses: a:p, b:p, ...)` for several, ordered as Node's `lookupAndConnectMultiple` orders them (each address once, families alternating from the first address's family; read from the node binary);
  - lookup failure: `getaddrinfo EAI_AGAIN|ENOTFOUND|EAI_FAIL <host>`;
  - `read ECONNRESET`, `other side closed`, `Headers Timeout Error`;
  - `Body Timeout Error`: undici's `BodyTimeoutError` default message, read from the binary, not measured.
- Not matched by the port, still reqwest's text: TLS errors, other errnos (ENETUNREACH has Node's ` - Local (0.0.0.0:0)` suffix, EHOSTUNREACH, a reset or broken pipe while writing), a mix of refused and timed-out addresses, more than about 40 addresses in a connect timeout (Node tries each for 250 ms), `getaddrinfo` codes other than the three mapped. Hostname connect texts rest on the port's `getaddrinfo` order matching Node's `dns.lookup` order: ASSUMPTION (unverified) for hosts with mixed families.
- The Rust SUT image (debian bookworm-slim) without `ca-certificates` has no OS CA store; rustls-platform-verifier then refuses to build a client ("No CA certificates were loaded from the system"). Decision 9 item 6 rules on it.

## Drafted differences-chapter entries

### Stack frames on the 400 page of an undecodable route parameter (decision 9 item 1, design §5.4)
- Before (JS): `GET /github-ratelimit/%zz` answers finalhandler's 400 page. With `NODE_ENV=production` the page holds `Bad Request`. Otherwise it holds the escaped `err.stack`: express's message line and the JavaScript frames.
- After (Rust): the same status, headers and page. With `NODE_ENV=production` it holds `Bad Request`. Otherwise it holds express's message line only, without the frames.
- Why: the frames name JavaScript files and line numbers of the Node installation (runtime text, design §5.4). The message line is authored by express (`router/layer.js` `decode_param`) and is kept.
- Minimal example, `NODE_ENV` unset:
  - JS: `<pre>URIError: Failed to decode param &#39;%zz&#39;<br> &nbsp; &nbsp;at decodeURIComponent (&lt;anonymous&gt;)<br> &nbsp; &nbsp;at decode_param (/app/node_modules/express/lib/router/layer.js:172:12)<br> ...</pre>`
  - Rust: `<pre>URIError: Failed to decode param &#39;%zz&#39;</pre>`
- Migration path: none needed. Production deployments set `NODE_ENV=production` and see no difference. Nothing should parse the development page.

### Error texts of transport failures that undici words differently (decision 9 item 4, design §5.4)
- Before (JS): a GitHub request without a response fails with undici's message as a status-500 `RequestError`. The rate-limit endpoint shows it as `installation error: <message>` (BUG-032).
- After (Rust): undici's texts for the measured kinds:
  - `connect ECONNREFUSED <address>:<port>`, or `""` for several addresses
  - `Connect Timeout Error (...)`
  - `getaddrinfo EAI_AGAIN|ENOTFOUND|EAI_FAIL <host>`
  - `read ECONNRESET`
  - `other side closed`
  - `Headers Timeout Error`
  - `Body Timeout Error`
  
  Other kinds carry reqwest's text:
  - TLS errors (certificate or host name)
  - other errnos, among them ENETUNREACH with Node's local-address suffix, EHOSTUNREACH, and a reset or broken pipe while writing
  - a host whose addresses are partly refused and partly time out
  - a connect timeout over more than about 40 addresses (Node tries each for 250 ms)
  - `getaddrinfo` codes other than the three mapped
  
  The `installation error: ` prefix is the same.
- Why: these are library error texts (design §5.4). The port's HTTP and TLS stack is reqwest with rustls, not undici.
- Minimal example: a host that answers no TCP connection with ENETUNREACH. JS: `installation error: connect ENETUNREACH 10.9.9.9:81 - Local (0.0.0.0:0)`. Rust: reqwest's error chain, `installation error: error sending request for url (http://10.9.9.9:81/rate_limit): client error (Connect): tcp connect error: <OS text>` (shape from the port's tests; the OS text for this errno is not measured).
- Goldens: a golden whose output contains such a text writes a typed placeholder (`<transport-error>`) for it. No such golden exists yet.
- Migration path: do not match on these texts. Match on the `installation error: ` prefix, or on the status.

### Address order in a multi-address connect timeout (decision 9 item 5)
- Before (JS): `Connect Timeout Error (attempted addresses: <a>:<port>, <b>:<port>, timeout: 10000ms)` lists the addresses in the order `dns.lookup` returned them, families alternating.
- After (Rust): the same text, with the addresses in the order of the port's own `getaddrinfo` call, families alternating as Node does.
- Why: ASSUMPTION (unverified): both orders are equal. For a mixed-family host, Node's and the port's `getaddrinfo` hints differ. Either order reaches the same host.
- Minimal example: a host with `fd00::9` and `10.9.9.9` that drops SYNs. Both name both addresses; the order may differ.
- Migration path: none; no golden depends on the order of a mixed-family host.
