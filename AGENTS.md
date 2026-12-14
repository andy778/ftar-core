# AGENTS.md - rules for every agent and contributor

These rules bind every AI agent and human contributor. `CLAUDE.md` holds day-to-day instructions; if they disagree, this file wins.

## 1. Provenance and licence
- ftar is a Rust port of OpenFTA (GPL-2.0-or-later, (c) 2005 FSC Limited). Keep that attribution in README, LICENSE and the crate metadata. Never remove it.
- Behaviour comes from the OpenFTA sources (C in `src/lib`, branch `dev` of andy778/OpenFTA), its manual, and tests. Do not copy code from non-GPL-compatible projects.
- No binary assets (icons, fonts, images) without a licence and an entry in `ATTRIBUTION.toml`.

## 2. Layering (enforced by `cargo xtask layers`)
- `crates/*` are headless libraries. They must never depend on egui, eframe, winit, rfd or any window/dialog crate.
- `apps/*` are thin frontends (CLI, GUI). Logic lives in crates; an app only wires UI to it.
- Every user-visible capability must exist as a headless function/tool first, then in the GUI. If you can only test it by clicking, it is not done.

## 3. Never panic
Every `.fta`, `.ped`, script and keystroke is untrusted input. In non-test code: no `unwrap`/`expect`/`panic!` unless provably infallible (comment why), no indexing with input-derived positions, bounded recursion and allocation, no `unsafe`. Return `Result` with the crate's `Error`. Every crash fix gets a regression test.

## 4. Tests are the contract
- Properties and a brute-force oracle (`tests/verify.rs`) beat hand-written expectations.
- An oracle computes from first principles. It never reuses a value or formula from the code under test: one that divided by the code's own top probability confirmed the importance bug instead of catching it (#224).
- Do not skip or loosen a check unless the reason applies to that very quantity. Say why in a comment.
- Test the invariants of a result, not only examples: bounds, limits, sums (one cut set holding every event gives 100%).
- Compare against the original engine's behaviour; record discrepancies in `docs/VERIFICATION.md`.
- GUI changes need a headless test (`egui_kittest`) in `apps/ftar-gui/tests`. Widgets must have accessible names; the harness fails otherwise.
- Prove a new test fails without the fix.

## 5. Gates before every commit
`cargo xtask ci` = `fmt --check`, `typos`, `machete` (unused dependencies), `clippy -D warnings`, `layers`, `test` (cargo-nextest when installed, plus doctests), `doc` (rustdoc `-D warnings`), `deny` (bans, licences, sources). typos, machete and deny are skipped locally when their tool is missing and required in CI; builds use `--locked`. CI runs the same command on Linux and Windows, and nightly on macOS. Do not weaken a gate to get green.

## 6. Parallel agents
Use one git worktree and one `CARGO_TARGET_DIR` per agent, with `CARGO_INCREMENTAL=0`, and delete the target dir (and the worktree) once the branch is merged. Keep per-agent target dirs: a shared one makes parallel agents block on cargo's build lock. Touch only the crate/files your task names; add one `pub mod` line per new module. Commit to your branch; the coordinating agent merges. Never push `master` directly from a worktree agent.

## 7. Commits
Small, green, one topic per commit. Branch `<type>/<slug>`; PR into `master`; merge when CI is green.

## 8. Learn from every bug
Fixing the reported case is not enough; stop the same kind of bug from coming back.
- Put a **Lessons learned** section in the fix's PR description: the root cause, why no test or gate caught it, and what now prevents the whole class.
- Search for other places with the same cause, and fix them or file an issue.
- Add a guard against the class, strongest first: a type or function that makes the mistake impossible, then an automated check (`cargo xtask ci`), then test cases that cover the neighbouring cases too. A written rule is the last resort.
- If no guard is worth its cost, say so and why in that section.

## 9. Changing what a value means
- Give a value with a new meaning its own name or field. Never repurpose a variable or field that other code still reads in its old meaning (#224: `top` became the exact value, while the importances still divided by it as the cut sets' value).
- Before changing what a value means, find every reader and decide for each which meaning it needs.
- When a result mixes readings (the exact top beside cut sets that read XOR as OR and PRIORITY-AND as AND), every number says which one it uses, and a test pins each number to its reading.
