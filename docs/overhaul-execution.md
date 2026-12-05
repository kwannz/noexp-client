# Phase 8 / 9 execution record

This work belongs to `swarm/overhaul-integration` in the dedicated
`codex-overhaul-p8-p9` worktree. The starting revision is
`b451319edb9131b1d47e8fd39186feef8b3ce829`. No changes are made in the main
worktree, and no push or tag is authorized.

## Work and acceptance

- [x] Read the engineering rules and the Principles section of `poteto-mode`.
- [x] Frame the work using the handoff: Phase 8 integration and five Phase 9 deliverables.
- [x] Merge the supplied Phase 8A and Phase 8B revisions without conflicts.
- [ ] Obtain the three master plan files, absent from this checkout and its Git tree.
- [x] Verify exhaustive event metadata matching with a compiler mutation.
- [x] Audit and complete the saved Phase 8C refactor, then run all Phase 8 gates.
- [x] Implement and test the same-kernel CLI and JSONL RPC protocol.
- [x] Implement and test interactive PTY sessions and approved detachment (CLI/history integration pending).
- [x] Implement workspace mentions and dynamic ancestor/glob context rules.
- [x] Implement per-hunk review and crash-recoverable undo/redo intents (Composer integrated; PTY/history concurrency hardening pending).
- [x] Implement and inspect the sidebar rail, Settings modal, notifications and entity pages.
- [ ] Update the ledger, property map, README and changelog alongside each unit.
- [ ] Run the final gates, benchmarks, immutable-contract comparison and real acceptance.
- [ ] Audit the decision trail and report the final clean revision.

Implementation follows the existing kernel and command registry. Each unit has a
ledger ID, a regression or contract check, and its own commit. The Phase 8C patch
changes 28 existing files and adds one shared runner; it is treated as unverified
input until the diff and behavior have been checked.

Completion requires all requested commands to pass on the final tree, no changes
to the three immutable contracts, and observed real application behavior. Missing
gateway credentials, remote SSH configuration, native formal tools or platform
access are recorded as untested, never as successful acceptance.

The decision log is [overhaul-decisions.tsv](overhaul-decisions.tsv). Local command
logs live under ignored `bench/results/overhaul/`. Phase boundaries are verified
before starting the next unit; final integration repeats the complete gates.

## Phase 8 accepted result

The accepted refactor preserves strict computer-response parsing, restores the
256-token context boundary and fan-out error reporting, retains tool-result file
markup, and reports every bounded worker outcome including panics. Cancellation
waits for cache readers before invalidating computer targets. Regression tests
failed on the affected candidate implementations and passed after correction.

The full accepted test run passed 515 Node tests and the Rust suites. Strict
checks passed all 22 enforced rules. Formal verification passed the bounded and
runtime-trace checks; native Kani and TLC remain unavailable and are explicitly
reported as skipped. Product LOC is 107,556 (72,591 Rust + 33,674 frontend + 1,291
pi extension), 837 below the verified Phase 1–7 tip.

## Phase 9 work units

CLI/RPC, terminal lifecycle, and undo/review can be developed in isolated worker
worktrees. Context mentions and application chrome remain in the integration
worktree. Each worker owns its tree, provides runtime checks and a commit, and
its result is inspected before integration. Shared kernel exports, dependency
locks, ledgers and bindings are reconciled by the integration owner. Final
verification runs on the combined tree with no concurrent edits.
