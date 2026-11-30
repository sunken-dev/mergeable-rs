# Probot's default app

Status: accepted by the user (2026-11-30, option (b): the port does not serve the default app's routes); recorded in `docs/migration/divergence-decisions.md`, "User decisions (2026-11-30)".

## Drafted differences-chapter entry

### `/`, `/probot` and `/probot/static/`
- Before (JS): `probot run` loads Probot's `defaultApp`. `GET /` answers 302 to `/probot`; `GET /probot` serves a landing page with the package name, version and description; `/probot/static/` serves the page's css and images.
- After (Rust): all three answer Express's 404 page (`Cannot GET /`, `Cannot GET /probot`, ...), like every other unknown route.
- Why: user decision; the page is a Probot convenience and no part of mergeable's behaviour. The reference helm chart (`reference/mergeable/helm/mergeable/templates/deployment.yaml`) probes `/probot` for liveness and readiness; the ported chart probes `/ping`.
- Minimal example: `curl -i http://localhost:3000/probot` returns 200 with HTML in JS and 404 in Rust.
- Migration path: use the ported helm chart, or point liveness and readiness probes (and any monitor) at `/ping`, which answers `PONG` in both.
