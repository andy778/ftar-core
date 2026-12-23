# ftar-core

[![CI](https://github.com/andy778/ftar-core/actions/workflows/ci.yml/badge.svg)](https://github.com/andy778/ftar-core/actions/workflows/ci.yml)
[![Nightly macOS](https://github.com/andy778/ftar-core/actions/workflows/nightly-macos.yml/badge.svg?branch=master)](https://github.com/andy778/ftar-core/actions/workflows/nightly-macos.yml)
[![Coverage](https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fandy778%2Fftar-core%2Fbadges%2Fcoverage.json&cacheSeconds=3600)](https://github.com/andy778/ftar-core/actions/workflows/coverage.yml)
[![Mutation score](https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fandy778%2Fftar-core%2Fbadges%2Fmutants.json&cacheSeconds=3600)](https://github.com/andy778/ftar-core/actions/workflows/mutants.yml)
[![Cognitive complexity](https://img.shields.io/badge/cognitive%20complexity-%E2%89%A4%2025-brightgreen)](clippy.toml)
[![Release](https://img.shields.io/github/v/release/andy778/ftar-core?logo=github&cacheSeconds=300)](https://github.com/andy778/ftar-core/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/andy778/ftar-core/total?logo=github&cacheSeconds=300)](https://github.com/andy778/ftar-core/releases)
[![License](https://img.shields.io/github/license/andy778/ftar-core?cacheSeconds=300)](LICENSE)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/andy778/ftar-core/badge)](https://scorecard.dev/viewer/?uri=github.com/andy778/ftar-core)

**ftar is a fault tree analysis tool: draw how a system can fail, and get the minimal cut sets and the
probability of the failure.** It is a Rust port of [OpenFTA](https://github.com/luyangshang/OpenFTA)
(unmaintained since 2013), opens its `.fta`/`.ped` files and gives the same results, and runs as a desktop app,
a command line tool and an MCP server for AI agents, on Linux, Windows and macOS.

![ftar's main window: the theatre example tree on the canvas, the probability analysis on the right](docs/images/gui.png)

**[Download the latest release](https://github.com/andy778/ftar-core/releases/latest)** ·
[User guide](docs/USER-GUIDE.md) · [AI example](docs/AI-EXAMPLE.md) · [How it is verified](docs/VERIFICATION.md) · [Architecture](docs/architecture.md)

## What is fault tree analysis?

A fault tree starts from one unwanted event at the top and breaks it down, through **AND** and **OR** gates, into
the basic failures that cause it. Each basic event has a probability. From the tree, ftar works out:

- **Minimal cut sets**: the smallest combinations of basic failures that cause the top event.
- **Top event probability**: exact (inclusion-exclusion) with upper and lower bounds, or by Monte Carlo simulation.
- **Importance**: how much each basic event contributes to the top event.

Take OpenFTA's own example, the power supply to an operating theatre. Power is lost only when the mains fails
**and** the backup does not take over; the backup fails when its generator **or** its relay fails:

<p align="center"><img src="docs/images/theatre.svg" alt="Fault tree: Electrical power to operating theatre fails = AND of Mains power fails (0.03) and Backup generator fails to start, which is OR of Backup generator relay fails (0.05) and Backup generator fails (0.02)" width="420"></p>

```console
$ ftar cutsets theatre.fta
2 minimal cut sets
   1  GEN_FAIL MAINS_FAIL
   2  MAINS_FAIL RELAY_FAIL

$ ftar prob theatre.fta
...
Exact value : 2.0643378107574753E-3

Primary event analysis:
 Event           Failure contrib.     Importance
 GEN_FAIL        5.940398007973424E-4 28.78%
 MAINS_FAIL      2.0940398007973423E-3 101.44%
 RELAY_FAIL      1.5E-3               72.66%
```

So the theatre loses power with probability about 0.2%, and the mains is in every way it can happen.

## What you get

| | |
|---|---|
| **Desktop app** (`ftar-gui`) | Draw and edit trees with OpenFTA's symbols, edit the primary event database, run every analysis, view and print reports, export PNG/SVG, page setup and print preview. Menus and shortcuts follow OpenFTA ([GUI-PARITY.md](docs/GUI-PARITY.md)). |
| **Command line** (`ftar`) | `cutsets`, `prob`, `mc`, `time`, `draw`, `convert`, `bundle`: scriptable, for CI pipelines and batch runs. |
| **AI agents** (`ftar mcp`) | An MCP server and JSON tools, so an agent can build, analyse and draw trees ([mcp.md](docs/mcp.md)). |
| **Files** | OpenFTA's `.fta` + `.ped`, and `.ftt`, a plain-text format you can write by hand and diff, also read and written by [PFTA](https://github.com/public-fta/pfta) ([TEXT-FORMAT.md](docs/TEXT-FORMAT.md)). |
| **Time-dependent analysis** | PFTA's q(t), ω(t) and rate over time with uncertainty bands and importance measures. |

## Can I trust the numbers?

ftar was checked against the original, not just ported:

- A native build of OpenFTA's C core (`tools/openfta-native/`) wrote reports for every example tree.
  ftar's cut sets reports are **identical**, and its probability reports agree to float precision.
- A brute-force oracle evaluates each tree by truth table and is compared with the analysis on generated trees.
- An independent tool: SCRAM's benchmark trees (including Rauzy's Chinese and Baobab trees from the Aralia set)
  give the cut sets, probabilities and importances SCRAM's own tests expect.
- Every input is treated as untrusted: no `unsafe`, no panics on bad files, parsers fuzzed on every pull request,
  mutation testing and coverage tracked (badges above).

Details and the known differences from OpenFTA: [docs/VERIFICATION.md](docs/VERIFICATION.md).

## How it fits together

```mermaid
flowchart LR
    files[".fta + .ped<br/>.ftt"] --> core
    subgraph crates [headless libraries]
        core["ftar-core<br/>parse, cut sets,<br/>probability, Monte Carlo"]
        render["ftar-render<br/>draw, print"]
        auto["ftar-automation<br/>JSON tools"]
        mcp["ftar-mcp<br/>MCP server"]
    end
    core --> render
    core --> auto
    render --> auto
    auto --> mcp
    mcp --> cli["ftar<br/>command line,<br/>ftar mcp for AI agents"]
    core --> gui["ftar-gui<br/>desktop app"]
    render --> gui
```

All logic lives in headless crates; the CLI, GUI and MCP server are thin frontends over them
([architecture.md](docs/architecture.md)).

## Install

Download the archive for your platform from the [latest release](https://github.com/andy778/ftar-core/releases/latest)
and unpack it; it holds `ftar` and `ftar-gui`. Every file is signed (see [Verifying a download](#verifying-a-download)).

Or build from source with a recent stable Rust:

```sh
cargo run --release -p ftar-gui -- crates/core/tests/data/theatre.fta
```

## Usage

```
cargo run --release -p ftar-cli -- prob crates/core/tests/data/theatre.fta
cargo run --release -p ftar-cli -- cutsets crates/core/tests/data/top.fta     # follows transfer-in trees
cargo run --release -p ftar-cli -- mc crates/core/tests/data/theatre.fta --trials 1000000
cargo run --release -p ftar-cli -- prob crates/core/tests/data/text/theatre.ftt   # the text format
cargo run --release -p ftar-cli -- convert theatre.fta theatre.ftt                # .fta + .ped <-> .ftt
cargo run --release -p ftar-cli -- time crates/core/tests/data/text/pumps.ftt     # q, ω and rate over time (PFTA)
cargo run --release -p ftar-cli -- draw crates/core/tests/data/theatre.fta theatre.svg
```

Commands: `info`, `cutsets`, `prob`, `mc`, `time`, `draw`, `convert`, `bundle`, `unbundle`, `tools`, `call`, `run`,
`mcp`; options `--order --terms --time --trials --seed`. `ftar` with no arguments prints the full help.

Java 21 baseline of the original: <https://github.com/andy778/OpenFTA/tree/dev>.

## Status in detail

- [x] `.fta` tree and `.ped` primary-event database parsers
- [x] Transfer-in / transfer-out trees (multi-file), cycle detection
- [x] Text format `.ftt` (docs/TEXT-FORMAT.md): tree and event database in one plain-text file, PFTA-style paragraphs, for writing by hand and diffing; `ftar convert` to and from `.fta`/`.ped`, opened and saved by the GUI, CLI and MCP tools, lossless for every OpenFTA example
- [x] Minimal cut sets with OpenFTA semantics (XOR read as OR, analysed/not-analysed conditions, order limit)
- [x] XOR as a true exclusive OR: exact top probability (binary decision diagram) and Monte Carlo, unlike OpenFTA
- [x] PRIORITY-AND in order (inputs failing left to right): top probability and Monte Carlo, unlike OpenFTA; the analysis falls back to AND when a gate's inputs share events
- [x] Exact top-event probability by inclusion-exclusion with per-term bounds, failure-rate (`L`) events via unit time, event importance
- [x] Monte Carlo simulation (reproducible per seed)
- [x] PFTA compatibility (docs/TEXT-FORMAT.md): `.ftt` reads and writes [PFTA](https://github.com/public-fta/pfta)'s files (time-dependent `Fixed`/`ConstantRate`/`True`/`False` models, shared `Model:`s, parameter distributions, `VOTE(k)` and `NULL` gates, several top gates); `ftar time` quantifies q(t), ω(t) and rate over time with sampled uncertainty as PFTA does, with PFTA's importance measures (Birnbaum, criticality, Fussell–Vesely, prognostic, RAW, RRW), and writes its `.tsv` tables (also MCP/automation `analysis_time`); checked against an exact oracle (docs/VERIFICATION.md)
- [x] `ftar` CLI, JSON automation tools (`ftar tools|call|run`) and an MCP server (`ftar mcp --root DIR`, see docs/mcp.md)
- [x] GUI compared with OpenFTA's menus, shortcuts and dialogs item by item (docs/GUI-PARITY.md); the gaps are tickets
- [x] Compare numbers with reports from the original engine: a native build of OpenFTA's C core (`tools/openfta-native/`) made the fixtures in `crates/core/tests/data/openfta/`; cut sets reports are identical, probability reports agree to float precision (docs/VERIFICATION.md)
- [x] Compare with an independent tool: SCRAM's Open-PSA benchmark trees in `crates/core/tests/data/scram/` (Theatre, Lift, Three Motor, ne574, HIPPS, Two Train, 200 events, Chinese, Baobab 1 and 2) give SCRAM's cut sets, exact and rare-event probabilities and importances (docs/VERIFICATION.md)
- [x] Failure statistics report, text report files compatible with OpenFTA
- [x] Writing `.fta`/`.ped`, tree editing (GUI: add/delete/move/retype/rename, cut/copy/paste of whole branches (also between trees, with their event data; MCP/automation `tree_edit` move/copy), event database, OpenPED-style primary event editor (Edit > Primary events) that also lists the other trees in the folder using an event (an ftar addition; MCP/automation `event_usage`), undo/redo, save, unsaved-changes prompt)
- [x] Primary event database as its own window (OpenPED, File/Edit > Primary event database...): new/open/save/save as a `.ped` without a tree, export text file, copy events between the database and the tree's, link a tree event to a database event (asks when types differ); headless `database::{export_text, copy_events, link_node}`
- [x] GUI (egui): icon toolbar and symbol palette like OpenFTA's; tree canvas drawn as OpenFTA draws it (standard gate and event symbols, ids, probabilities, descriptions, tree/database header; shared with image export and print), View menu (zoom in/out with Ctrl+Plus/Minus, Set Zoom, a Tree Overview that shows and moves the visible area), editing, File/Edit/Analysis menus (Report > View / Print of the saved reports; Edit: Link, Shift Left/Right with OpenFTA's rules, Selected... / double-click to edit a symbol) (Analysis > Validate lists structural problems and selects their nodes), analyses, report and Monte Carlo failure-mode export, and a Time tab for PFTA's time-dependent analysis (chart of q, ω or rate over time with the sampled 5–95% band, values per time, importance measures, export of PFTA's tables)
- [x] Built-in help: Help menu with the user guide (docs/USER-GUIDE.md) and an About page with the licence
- [x] GUI Report > View: reopen the last saved Qualitative, Probability and Monte Carlo reports (`.crp`, `.prp`, `.mrp` next to the tree, written by each analysis run; disabled when missing). Report > Print is tracked in #56
- [x] Preferences (Edit > Preferences): pen, background, highlight and per-symbol fill colours plus monochrome mode, saved between sessions and used by the canvas, image export and print (headless: `ftar_render::Preferences`)
- [x] Image export (PNG/SVG) and printing: `ftar-render` draws the tree headlessly; GUI File > Export image / Print; `ftar draw`; MCP/automation `tree_export`
- [x] Page setup and print preview: page size, orientation, fit to one sheet or split across sheets (`ftar_render::page`); GUI File > Page setup and print preview; `ftar draw --page-size/--orientation/--fit/--sheet`; `tree_export` page options
- [x] Bug report bundles: a zip of a tree with its `.ped`, transfer-in trees and saved reports, since GitHub refuses `.fta`/`.ped` attachments; GUI File > Export bug report bundle / Import bundle, `ftar bundle` / `ftar unbundle` (`ftar-bundle`)
- [x] Fuzzing: cargo-fuzz targets for the `.fta`/`.ped` parsers, analysis and the MCP server, each run for 5 minutes on every PR that changes code (fuzz/README.md)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) (rules in [AGENTS.md](AGENTS.md)) and the [Code of Conduct](CODE_OF_CONDUCT.md).

## Releases

Pushing a tag `vX.Y.Z` (it must equal `version` under `[workspace.package]` in `Cargo.toml`, which every crate
shares) runs `.github/workflows/release.yml`:
it builds `ftar` and `ftar-gui` with `cargo build --release --locked` for Linux (x86_64), Windows (x86_64) and macOS
(arm64), smoke-tests the CLI, packages each platform (binaries, LICENSE, NOTICE, README, docs), and publishes a GitHub release with
the archives, `SHA256SUMS.txt` and `ftar-vX.Y.Z.sigstore.json` (signed SLSA build provenance for every file, see below). The same workflow runs as a build-only dry run on manual dispatch and on pull requests that
touch `Cargo.toml`, `Cargo.lock` or the workflow.

### Verifying a download

Every release file has a build provenance attestation, signed with Sigstore by the release workflow. It proves the file was
built by `.github/workflows/release.yml` in this repository from the tagged commit. With the [GitHub CLI](https://cli.github.com):

```sh
gh attestation verify ftar-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz --repo andy778/ftar-core
# offline, with the bundle attached to the release:
gh attestation verify ftar-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz --repo andy778/ftar-core \
  --bundle ftar-vX.Y.Z.sigstore.json
```

`sha256sum -c SHA256SUMS.txt --ignore-missing` checks a download against the checksums (the checksum file is attested too).

## Security

Report security issues as public [issues](https://github.com/andy778/ftar-core/issues); see [SECURITY.md](SECURITY.md).
