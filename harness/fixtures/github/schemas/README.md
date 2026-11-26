# Vendored GitHub REST response schemas

The JSON Schemas (draft 4) the GitHub response fixtures in `..` are validated
against by `harness/tests/github_fixtures.rs`. Tests read only these files.

- Source: https://github.com/github/rest-api-description
- Commit: `36dd877176930e2f62cba7f678b818a7af1dad65`
- Files, one subdirectory each (`ghes-3.16/` only for the classic Projects API, see below):
  - `ghes-3.23/`: `descriptions/ghes-3.23/dereferenced/ghes-3.23.deref.json`
    (GitHub Enterprise Server 3.23, the newest GHES description at that commit)
  - `api.github.com/`: `descriptions/api.github.com/dereferenced/api.github.com.deref.json`
  - `ghes-3.16/`: `descriptions/ghes-3.16/dereferenced/ghes-3.16.deref.json`

  All are OpenAPI 3.0.3 with `$ref`s already inlined. Every fixture except the classic Projects ones must
  validate against both of the first two.
- Content: for each `<description>/<name>.schema.json`, the `application/json` schema of
  one operation's response (operation id and status listed in
  `xtask/src/github_schemas.rs`, `SCHEMAS` and `CLASSIC_SCHEMAS`). OpenAPI's `nullable: true` is
  rewritten as a `null` type (or `anyOf` with `{"type": "null"}`), and
  `$schema` names draft 4. Nothing else is changed.

Regenerate (manual step, downloads about 240 MB):

```
cargo xtask github-schemas
```

To move to another commit or GHES version, change `COMMIT` / `DESCRIPTIONS` in
`xtask/src/github_schemas.rs`, rerun, and update this file.

## Webhook payloads

`webhooks.check-run-rerequested`, `webhooks.check-suite-completed`, `webhooks.issues-opened`, `webhooks.push` and `webhooks.status` are the `application/json` request body schemas of the webhooks `check-run-rerequested`, `check-suite-completed`, `issues-opened`, `push` and `status` in the `x-webhooks` section of the GHES 3.23 and api.github.com descriptions (`WEBHOOK_SCHEMAS` in `xtask/src/github_schemas.rs`; same conversion). `harness/fixtures/payloads/check_run.payload.json`, `check_suite.payload.json`, `issues.payload.json`, `push.payload.json` and `status.payload.json` validate against both; scenarios change their `action` and other fields with a delivery `patch`. `pr.payload.json` is the reference's fixture, kept unchanged. It fails the current `pull-request-edited` schema (vendored as `webhooks.pull-request-edited`) in exactly the fields `pull_request.auto_merge`, `labels[].archived_at`/`archived_by` and `requested_teams[].type`; `pr_payload_fails_its_webhook_schema_only_in_the_known_fields` asserts that error set so any other change surfaces.

ASSUMPTION (unverified): `search.issues-and-pull-requests.json` carries `search_type: lexical` only because the vendored schema requires `search_type`; whether GitHub returns it for a plain issue search is not verified.

## Classic Projects API

`projects.list-for-repo`, `projects.list-columns` and `projects.list-cards` stand for the classic Projects API (design 6.3), which the GHES 3.23 and api.github.com descriptions no longer contain. Their schemas come from `descriptions/ghes-3.16/dereferenced/ghes-3.16.deref.json` at the same commit (operation ids `projects-classic/list-for-repo`, `projects-classic/list-columns`, `projects-classic/list-cards`) and live in `ghes-3.16/`; those fixtures validate against GHES 3.16 only.

## License of the source

The schemas are derived from github/rest-api-description, distributed under the
MIT License:

```
MIT License

Copyright (c) 2020 GitHub

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
