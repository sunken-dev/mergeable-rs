# Review log

Pair-reviewer checkpoint decisions (design §7.2), newest last.

## Checkpoint 1 — design doc commit
- Findings: 2 MAJOR (scheduler/test.js missing from traceability; no proof the comparison logic works) and 8 MINOR; all resolved in the design before commit, except m8 (local reference checkout has a modified package-lock.json), which is handled when the pinned submodule is added.
- REVIEW-LOOP: NOT REQUIRED — documentation only, no code, goldens, CI or security-sensitive changes.
- Verdict: CONTINUE

## Checkpoint 2 — phase-1 harness plan (+ design alignment)
- Findings: 1 BLOCKING (300 ms settle window vs Probot 13 throttling/retry and frozen clock → missed requests), 6 MAJOR (/api/v3 prefix, header contract undecided, test.each traceability count, default SUT contradicting design, no-internet not enforced, container→fake reachability on Linux), 8 MINOR. All resolved in the plan; design §5.6/§6.4 aligned.
- REVIEW-LOOP: REQUIRED — the plan fixes the comparison/normalization/quiescence contract and CI gates.
- Review loop round 1: CHANGES REQUESTED — 1 BLOCKING (SUT port cannot be published from an internal-only network), 5 MAJOR (host views vs relay, auth headers dropped, fake-timers single install / tick advances clock, optional now, single canary), 7 MINOR. All resolved in the plan.
- Review loop round 2: CHANGES REQUESTED — 1 MAJOR (app JWT verbatim in goldens), 3 MINOR (npm pinning contradiction, fixed container names, stale task refs). All resolved.
- Verdict after fixes: pending review loop round 3 (result in commit body).

## Checkpoint 3 — Task 1: workspace bootstrap
- Task review: approved after 1 fix round (with-js steps deferred until they exist, spawn errors printed, deny warnings silenced). LICENSE verified identical to the reference.
- Pair reviewer: 4 MINOR (with-js silently green, missing_docs lint, --locked, process reminders); fixed.
- REVIEW-LOOP: REQUIRED (CI gate) — the read-only task reviewer re-reviews the complete staged set including this entry; result in commit body.
