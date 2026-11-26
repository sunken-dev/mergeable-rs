'use strict'
// Entry point of the JS SUT container. Mirrors the argv path of probot/lib/run.js
// (what `probot run ./index.js` executes, Probot 13.0.2 as pinned by the reference
// lockfile) with exactly one difference: the Probot class gets an Octokit with
// retry and throttling disabled (see README.md, "Harness interventions").
// Probot internals are loaded from the reference's own node_modules.

const { createRequire } = require('node:module')

const appRequire = createRequire('/app/package.json')
const probotRequire = createRequire(appRequire.resolve('probot/lib/run.js'))

const { Probot, Server, ProbotOctokit } = probotRequire('./index.js')
const { setupAppFactory } = probotRequire('./apps/setup.js')
const { getLog } = probotRequire('./helpers/get-log.js')
const { readCliOptions } = probotRequire('./bin/read-cli-options.js')
const { readEnvOptions } = probotRequire('./bin/read-env-options.js')
const { defaultApp } = probotRequire('./apps/default.js')
const { resolveAppFunction } = probotRequire('./helpers/resolve-app-function.js')
const { isProduction } = probotRequire('./helpers/is-production.js')
const pkgConfModule = probotRequire('pkg-conf')
const pkgConf = pkgConfModule.__esModule ? pkgConfModule.default : pkgConfModule
const { config: loadDotenv } = probotRequire('dotenv')

// Function-form defaults run last, on the options Probot's own defaults layer
// (getProbotOctokitWithDefaults) passes in: that layer always sets `throttle`
// (rate-limit callbacks), which would shallowly replace object-form defaults,
// and ProbotOctokit then fills in `enabled: true`.
const HarnessOctokit = ProbotOctokit.defaults((options) => ({
  ...options,
  retry: { ...options.retry, enabled: false },
  throttle: { ...options.throttle, enabled: false }
}))

// The argv `probot run ./index.js` hands to run(): probot's bin spawns probot-run.js.
const PROBOT_RUN_ARGV = [process.execPath, appRequire.resolve('probot/bin/probot-run.js'), './index.js']

async function main () {
  loadDotenv()
  const envOptions = readEnvOptions()
  const cliOptions = readCliOptions(PROBOT_RUN_ARGV)
  const {
    logLevel: level, logFormat, logLevelInString, logMessageKey, sentryDsn,
    host, port, webhookPath, webhookProxy,
    appId, privateKey, redisConfig, secret, baseUrl,
    args
  } = { ...envOptions, ...cliOptions }
  const log = getLog({ level, logFormat, logLevelInString, logMessageKey, sentryDsn })
  const probotOptions = {
    appId,
    privateKey,
    redisConfig,
    secret,
    baseUrl,
    log: log.child({ name: 'probot' }),
    Octokit: HarnessOctokit
  }
  const serverOptions = {
    host,
    port,
    webhookPath,
    webhookProxy,
    log: log.child({ name: 'server' }),
    Probot: Probot.defaults(probotOptions)
  }

  let server
  if (!appId || !privateKey) {
    if (isProduction()) {
      if (!appId) {
        throw new Error('App ID is missing, and is required to run in production mode. ' +
          'To resolve, ensure the APP_ID environment variable is set.')
      } else if (!privateKey) {
        throw new Error('Certificate is missing, and is required to run in production mode. ' +
          'To resolve, ensure either the PRIVATE_KEY or PRIVATE_KEY_PATH environment variable is set and contains a valid certificate')
      }
    }
    server = new Server({
      ...serverOptions,
      Probot: Probot.defaults({
        ...probotOptions,
        appId: 1,
        privateKey: 'dummy value for setup, see #1512'
      })
    })
    await server.load(setupAppFactory(host, port))
    await server.start()
    return server
  }

  const pkg = await pkgConf('probot')
  const combinedApps = async (_app) => {
    await server.load(defaultApp)
    if (Array.isArray(pkg.apps)) {
      for (const appPath of pkg.apps) {
        const appFn = await resolveAppFunction(appPath)
        await server.load(appFn)
      }
    }
    const [appPath] = args
    const appFn = await resolveAppFunction(appPath)
    await server.load(appFn)
  }
  server = new Server(serverOptions)
  await server.load(combinedApps)
  await server.start()
  return server
}

module.exports = { HarnessOctokit }

if (require.main === module) {
  main().catch((error) => {
    console.error(error)
    process.exit(1)
  })
}
