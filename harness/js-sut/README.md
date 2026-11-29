# JS system under test

Container image that runs the pinned reference app (`reference/mergeable`,
Node 20) as the system under test for the behaviour harness. Build it with
`cargo xtask js-image`; the tag is `mergeable-js-sut:<short reference commit>`.

- `Dockerfile` installs the reference with `npm ci --omit=dev` into `/app` and
  the harness-only packages (`package.json` + `package-lock.json`:
  `@sinonjs/fake-timers`, `c8`) into `/harness`.
- `run.cjs` is the entry point; it does what `probot run ./index.js` does
  (Probot 13.0.2, `lib/run.js`), with the intervention below.
- `preload.cjs` is loaded with `node --require` and fixes the clock
  (`MERGEABLE_TEST_NOW`), optionally fakes the scheduler's interval timers
  (`MERGEABLE_TEST_FAKE_TIMERS=scheduler`, advanced via
  `POST /__harness/tick?ms=N` on `HARNESS_CONTROL_PORT`) and lets
  `NODE_V8_COVERAGE` runs write their coverage on SIGTERM.

## Harness interventions

- **Octokit retry and throttling are disabled** (`run.cjs`, `HarnessOctokit`).
  Reason: this is the reference's own intent for its tests
  (`__tests__/e2e/smoke.test.js`, `scheduler/test.js` pass
  `ProbotOctokit.defaults({ retry: { enabled: false }, throttle: { enabled: false } })`);
  retry/throttle traffic is excluded from comparison (design §2); and with
  throttling on, writes are spaced by at least 1 s (comments 3 s) while
  Bottleneck's waits grow under the frozen clock.
  That object form does not actually disable throttling when Probot builds the
  Octokit class: Probot's defaults layer always passes its own `throttle`
  options, which replace the object-form ones, and ProbotOctokit then sets
  `enabled: true`. `run.cjs` therefore uses function-form defaults that set
  `enabled: false` on the final options. The docker test
  `js_sut_octokit_throttling_and_retry_are_disabled` checks that it takes
  effect (and that the reference's form would not).

  Consequence for goldens (retry differences are out of scope per design §2):
  the production app recovers from a failed request that a later attempt
  answers successfully. `@octokit/plugin-retry` 6.0.1 retries up to 3 times
  on any status >= 400 except 400, 401, 403, 404, 422 and 451 (checked in
  image `mergeable-js-sut:6f55264`, offline: the only copy,
  `/app/node_modules/@octokit/plugin-retry`, has version 6.0.1, its
  `dist-node/index.js` sets `doNotRetry: [400, 401, 403, 404, 422, 451]`
  and `retries: 3` at lines 91-92 and retries when
  `error.status >= 400 && !state.doNotRetry.includes(error.status)` at line
  44, and no other file under `/app/node_modules` or `/app/lib` sets
  `doNotRetry`; Probot is 13.0.2); Probot's
  `onRateLimit` retries up to 2 times on a primary rate limit (429, or 403
  with `x-ratelimit-remaining: 0`). A secondary rate limit is not retried in
  either mode. The harness's JS SUT fails on the first such response instead.
  Harness rule, enforced by the scenario loader and the fake GitHub: a
  scenario must not stub a retryable or rate-limited GitHub (Octokit) response
  that is followed by a different response for the same matcher. Jira
  (jira-client) and web (node-fetch) clients do not retry, so their stubs are
  not restricted. A response repeated identically
  for every attempt (until the client gives up) stays valid, because it gives
  the same outcome with or without retries.

## Webhook proxy is inert (production install)

`WEBHOOK_PROXY_URL` makes Probot 13 call `createWebhookProxy`
(`probot/lib/server/server.js:73-78`), which imports `smee-client` and, when
the import fails, only logs "Run `npm install --save-dev smee-client` to
proxy webhooks to localhost." (`probot/lib/helpers/webhook-proxy.js`).
`smee-client` is a devDependency of the reference (`package.json`
devDependencies; `package-lock.json` marks it `"dev": true`), and the image
installs the reference with `npm ci --omit=dev`, as a production deployment
does. So with any `WEBHOOK_PROXY_URL` the JS SUT logs that warning and never
connects. The harness's fake webhook proxy records nothing in such runs (docker
test `webhook_proxy_is_inert_without_the_dev_only_smee_client`).

Parity target pending a design decision: `WEBHOOK_PROXY_URL` works with a
full npm install (dev dependencies included), while the production image
omits `smee-client`. Until that decision the harness records what the
production install does; note it for the differences chapter.

## Building behind a registry mirror or TLS-intercepting proxy

`cargo xtask js-image` forwards two optional build secrets to `npm ci`; neither
ends up in an image layer, and `npm ci` checks every tarball against the
lockfile integrity hashes:

- `JS_IMAGE_NPMRC=<path>`: an npmrc with the mirror's `registry=` and its
  credentials, e.g. `~/.npmrc`. Environment references in it (`${NAME}`,
  `${NAME?}`) are expanded by xtask from the host environment, with npm's
  rules, in memory only; the result reaches BuildKit through the docker
  process's `MERGEABLE_JS_SUT_NPMRC` variable (`--secret id=npmrc,env=…`)
  and is never written to disk or printed.
- `NODE_EXTRA_CA_CERTS=<path>`: an extra CA bundle.

Scenarios with `redis:` use the Redis image pinned by digest in
`harness/src/docker.rs` (`REDIS_IMAGE`); the first such run pulls it once
from Docker Hub (`docker run --pull missing`), later runs use the local copy.
