# JS coverage justifications

`cargo xtask coverage` records every scenario against the JS reference under V8 coverage and fails when a line or branch of `index.js`, `lib/**` or `scheduler/index.js` is uncovered and not listed here, or when an entry below points at something that is covered (stale).

## Entry format

Every entry is one list item (a line starting with `- `); everything else in this file is prose. Paths are relative to the reference root (`lib/...`). After the item marker the forms are:

```text
file:line — reason
file:first-last — reason
file:line (branch) — reason
```

`file:line`: the line is never executed.

`file:first-last`: a block of lines. Lines without code in the range are fine; a covered line in the range makes the entry stale.

`file:line (branch)`: a branch arm that is never taken, at the line where the arm starts. Line and branch entries are independent: a line entry does not excuse a branch and vice versa.

The dash is an em dash. The reason says why no scenario can reach it (dead code, unreachable guard, ...); an empty reason is rejected.

## Scope of the measurement

V8 writes coverage when the SUT process ends normally or by an unhandled-rejection exit (crash scenarios, `<sut-exited>`); the preload's SIGTERM handler covers the rest. Only a failing run (a scenario that errors before the SUT stops) contributes no coverage. The set of files must equal `index.js`, `scheduler/index.js` and every `lib/**/*.js` of the reference checkout; a report with more or fewer files fails the gate.

## Entries

- lib/validators/approvals.js:152-156 — TeamNotFoundError branch of required.owners: Owner.process never throws it (the membership lookup turns a 404 into "not a member", teams.js getMembershipForUserInOrg), and the branch's return value is destructured as a reviewer list by the caller, so it is dead code
