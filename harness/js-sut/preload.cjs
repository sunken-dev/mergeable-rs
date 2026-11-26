'use strict'
// Loaded with `node --require /harness/preload.cjs` before the reference app.
//
// MERGEABLE_TEST_NOW (RFC 3339, required): Date.now() and new Date() return this
// instant and do not advance on their own.
// MERGEABLE_TEST_FAKE_TIMERS=scheduler: setInterval/clearInterval are faked as
// well, and POST /__harness/tick?ms=N on HARNESS_CONTROL_PORT advances the fake
// clock (Date included) by N ms, firing due intervals. setTimeout is never faked:
// Probot and @octokit/webhooks rely on it.
// NODE_V8_COVERAGE set: SIGTERM/SIGINT exit the process normally so that V8
// writes its coverage files (a signal death skips them).

const http = require('node:http')
const FakeTimers = require('@sinonjs/fake-timers')

function requiredEnv (name) {
  const value = process.env[name]
  if (!value) throw new Error(`preload: ${name} must be set`)
  return value
}

const nowText = requiredEnv('MERGEABLE_TEST_NOW')
const now = Date.parse(nowText)
if (Number.isNaN(now)) throw new Error(`preload: MERGEABLE_TEST_NOW is not a valid date: ${nowText}`)

const mode = process.env.MERGEABLE_TEST_FAKE_TIMERS
if (mode !== undefined && mode !== 'scheduler') {
  throw new Error(`preload: unknown MERGEABLE_TEST_FAKE_TIMERS value: ${mode}`)
}
const scheduler = mode === 'scheduler'

const clock = FakeTimers.install({
  now,
  toFake: scheduler ? ['Date', 'setInterval', 'clearInterval'] : ['Date']
})

if (scheduler) {
  const controlPort = Number(requiredEnv('HARNESS_CONTROL_PORT'))
  const control = http.createServer((req, res) => {
    const url = new URL(req.url, 'http://control')
    const ms = url.searchParams.get('ms')
    if (req.method !== 'POST' || url.pathname !== '/__harness/tick' || !/^\d+$/.test(ms ?? '')) {
      res.writeHead(404).end()
      return
    }
    clock.tickAsync(Number(ms)).then(
      () => res.writeHead(200, { 'content-type': 'text/plain' }).end(new Date().toISOString()),
      (error) => res.writeHead(500, { 'content-type': 'text/plain' }).end(String(error))
    )
  })
  control.listen(controlPort)
  control.unref()
}

if (process.env.NODE_V8_COVERAGE) {
  for (const signal of ['SIGTERM', 'SIGINT']) {
    process.on(signal, () => process.exit(0))
  }
}
