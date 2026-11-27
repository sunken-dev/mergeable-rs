'use strict'
// Evaluates the library differential corpora with the reference app's own
// libraries (handlebars with mergeable's helpers, js-yaml, minimatch,
// moment-timezone). `cargo xtask corpora` runs it inside the JS SUT image:
//   node --require /harness/preload.cjs js-eval.cjs <input.json>
// with MERGEABLE_TEST_NOW (frozen clock) and TZ=UTC.
//
// Input: {library: [case input, ...]} (the cases of harness/corpora/<library>/
// cases.yml without their ids). Output on stdout: {library: [output, ...]},
// each output being the JSON text of one case's result, in case order.
//
// Results per library:
//   regex       {matched, groups} (groups: the captures of exec, index 0 = whole
//               match, null for a group that did not participate) or {error: true}
//   yaml        {value} or {error: true} (js-yaml 3 safeLoad: mergeable's own
//               reads of the pull request head, organisation and settings files)
//   yaml-probot the yaml cases through js-yaml 4 load(), as
//               @probot/octokit-plugin-config 2 reads the default-branch config
//               (without the plugin's `|| {}` and "not an object" check)
//   glob        true or false
//   handlebars  the rendered string or {error: true}
//   dates       by case shape: {input} formatDate's string; {a, b} the day
//               difference (a number); {time_zone, now?} {day, hour} of the
//               stale time_constraint; {days} the stale updated:< cutoff string
// Values JSON cannot carry are tagged: {"$undefined": true},
// {"$number": "NaN" | "Infinity" | "-Infinity" | "-0"},
// {"$date": ISO string or "Invalid Date"}, !!binary values as
// {"$buffer": base64} (a Buffer, js-yaml 3) or {"$uint8array": base64} (a plain
// Uint8Array, js-yaml 4) since they serialize differently, and a string
// with lone surrogates as {"$utf16": [code unit, ...]}.

const fs = require('node:fs')
const { createRequire } = require('node:module')

// stdout carries only the result; library logging (handlebars' log helper,
// moment's deprecation warnings) goes to stderr.
for (const method of ['log', 'info', 'debug']) console[method] = console.error

const appRequire = createRequire('/app/package.json')
appRequire('./lib/actions/handlebars/populateTemplate.js') // registers mergeable's helpers
const handlebars = appRequire('handlebars')
const yaml = appRequire('js-yaml')
const probotYaml = createRequire(appRequire.resolve('@probot/octokit-plugin-config'))('js-yaml')
const minimatch = appRequire('minimatch')
const moment = appRequire('moment-timezone')

function encode (value) {
  if (value === undefined) return { $undefined: true }
  if (typeof value === 'string' && !value.isWellFormed()) {
    return { $utf16: Array.from(value, (_, index) => value.charCodeAt(index)) }
  }
  if (typeof value === 'number') {
    if (Number.isNaN(value) || !Number.isFinite(value)) return { $number: String(value) }
    if (Object.is(value, -0)) return { $number: '-0' }
    return value
  }
  if (value instanceof Date) {
    return { $date: Number.isNaN(value.getTime()) ? 'Invalid Date' : value.toISOString() }
  }
  if (Buffer.isBuffer(value)) return { $buffer: value.toString('base64') }
  if (value instanceof Uint8Array) return { $uint8array: Buffer.from(value).toString('base64') }
  if (Array.isArray(value)) return value.map(encode)
  if (value !== null && typeof value === 'object') {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, encode(item)]))
  }
  return value
}

const ERROR = { error: true }

function attempt (evaluate) {
  try {
    return evaluate()
  } catch {
    return ERROR
  }
}

const evaluators = {
  regex: ({ pattern, flags, input }) => attempt(() => {
    const match = new RegExp(pattern, flags).exec(input)
    return {
      matched: match !== null,
      groups: match === null ? [] : Array.from(match, (group) => group === undefined ? null : encode(group))
    }
  }),
  yaml: ({ source }) => attempt(() => ({ value: encode(yaml.safeLoad(source)) })),
  'yaml-probot': ({ source }) => attempt(() => ({ value: encode(probotYaml.load(source)) })),
  glob: ({ pattern, path, options }) => attempt(() => minimatch(path, pattern, options)),
  handlebars: ({ template, context }) => attempt(() => encode(handlebars.compile(template)(context))),
  dates: (input) => attempt(() => {
    if ('input' in input) return encode(handlebars.helpers.formatDate(input.input))
    if ('a' in input) return encode(moment.duration(moment(input.a).diff(moment(input.b))).asDays())
    if ('time_zone' in input) return staleTimeConstraint(input)
    return staleCutoff(input.days)
  })
}

// lib/validators/stale.js:44-48 (moment() is the frozen clock unless `now` is given)
function staleTimeConstraint ({ time_zone: timeZone, now: instant }) {
  const now = (instant === undefined ? moment() : moment(instant)).utc(false)
  if (timeZone) now.tz(timeZone)
  return { day: encode(now.day()), hour: encode(now.hour()) }
}

// lib/validators/stale.js:54, 66-68
function staleCutoff (setting) {
  const days = setting || 20
  const secs = days * 24 * 60 * 60 * 1000
  const timestamp = new Date(new Date() - secs)
  return timestamp.toISOString().replace(/\.\d{3}\w$/, '')
}

const input = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'))
const output = {}
for (const [library, evaluate] of Object.entries(evaluators)) {
  output[library] = (input[library] || []).map((item) => JSON.stringify(evaluate(item)))
}
process.stdout.write(JSON.stringify(output))
