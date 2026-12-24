# SPDX-License-Identifier: CC-BY-SA-4.0
# PanLL — Project-Specific Claude Instructions

## Build Commands

> **Updated 2026-12-24.** #108 removed `deno.json` and #107 replaced the
> ReScript sources with stubs, so the old `deno task` / `npx rescript`
> commands that stood here no longer run and have been removed. The
> frontend is being ported to AffineScript (owner decision 2026-10-14, no
> ReScript restore), tracked in #148, which re-adds its build gates. These
> are the commands that work today.

```bash
# Backend library + unit tests (no GTK/WebKit needed)
cargo test --locked --lib -- --test-threads=1

# Desktop shell: needs Zig 0.15.2 on PATH, GTK 3 and WebKitGTK 4.1 dev packages
# (apt: libgtk-3-dev libwebkit2gtk-4.1-dev)
cargo build --locked --features gossamer --bin panll-gossamer
cargo test --locked --features gossamer -- --test-threads=1
```

## Development

```bash
# Run the desktop window. The backend serves public/ on
# http://127.0.0.1:8000/public/ and the window loads index.html from there.
cargo run --locked --features gossamer --bin panll-gossamer

# Headless (CI, containers): run under Xvfb and screenshot the root window
Xvfb :99 -screen 0 1400x900x24 &
DISPLAY=:99 cargo run --locked --features gossamer --bin panll-gossamer &
DISPLAY=:99 xwd -root -silent | convert xwd:- shot.png
```

Environment: `PANLL_FRONTEND_URL` (page to load), `PANLL_FRONTEND_DIR`
(directory served under `/public/`), `VERISIMDB_URL` (with or without
`/api/v1`), `PANLL_IDENTITY_STORE` (`local` or `verisim`),
`PANLL_CHORA_REGISTRY` (chora-registry checkout or its seed deed),
`PANLL_SCANS_FIXTURE` (a verisimdb-data `scans/` directory: read Hypatia's
scan files directly while VeriSimDB cannot return octad content),
`PANLL_REPO_DIR` (PanLL's own checkout, for its chora deed).

```bash
# Rebuild the AffineScript panels (src/ui/tea/RepoHealth.affine ->
# public/repo-health/) with the pinned affinescript compiler, and check the
# committed output still matches the source
AFFINESCRIPT_SRC=~/hyperpolymath/affinescript just ui-build
AFFINESCRIPT_SRC=~/hyperpolymath/affinescript just ui-check
```

## Testing

`cargo test` as above. `bun test tests/ui/` tests the compiled
repo-health panel. The other 143 JS test files under `tests/` target the
removed ReScript output and cannot run (`TEST-NEEDS.adoc`); #148 replaces
them.

## Architecture

- **TEA (The Elm Architecture)** in ReScript — Model/Msg/Update/View/Subscriptions
- **Gossamer** (Zig + WebKitGTK) backend — migrated from Tauri 2.0
- **Elixir/BEAM** optional middleware (`beam/panll_beam`)
- **106 panels** across four panes: Panel-A (Ambient), Panel-L (Logic, role: Symbolic), Panel-N (Neural), Panel-W (World). Panel-L + Panel-N orbit Panel-W in the Binary Star core; Panel-A surrounds as ambient substrate.

## Key Files

| File | Purpose |
|------|---------|
| `src/View.res` | Main view renderer — dispatches to panel components |
| `src/Update.res` | State transition kernel (~7500 lines) |
| `src/Model.res` | State composition root (includes domain modules) |
| `src/Msg.res` | TEA message variants |
| `src/App.res` | Application entry point |
| `src/Storage.res` | localStorage persistence layer |
| `src/tea/` | Custom TEA runtime (18 modules — permanent, not rescript-tea) |
| `src/model/` | Domain type modules (PaneModel, EchidnaModel, VeriSimModel, GovernanceModel, etc.) |
| `src/core/` | Engines (AntiCrash, OrbitalSync, Contractiles, TypeLLEngine, VabEngine, etc.) |
| `src/commands/` | Gossamer bridge commands (invoke wrappers) |
| `src/components/` | Panel view components |
| `src/modules/` | Module registry + TypeLLService (cross-panel type intelligence) |
| `src-gossamer/` | Rust backend (migrated from src-tauri/) |

## Critical Rules

- **NEVER use Tauri** — project migrated to Gossamer. All backend refs use `src-gossamer/`
- **NEVER use TypeScript** — AffineScript only (ReScript is also banned; RS/TS/JS → AffineScript → typed-wasm)
- **JS runtime: Bun** (estate primary, owner 2026-10-14), then pnpm, then npm. Deno is retired estate-wide (2026-09-22): add no new Deno tooling. npm is still how the ReScript compiler is fetched until AffineScript replaces it.
- **Panels, not panes** — PanLL uses "panels" terminology
- **TEA pattern only** — no MVC, no Redux, no hooks. Model -> Msg -> Update -> View
- **All state in Model.model** — no global mutable state
- **Anti-Crash validates ALL neural tokens** — no inference bypasses the circuit breaker

## ReScript Conventions

- Use `list{}` for vdom children: `Tea_Html.div(list{}, list{...})`
- Use `Events.onClick` / `Events.onInput` for event handlers
- Pattern match exhaustively on all variant types
- Domain model types go in `src/model/` — `Model.res` only composes via `include`
- Command wrappers go in `src/commands/` using `Tea_Cmd.call` pattern

## Ports and Services

| Service | Port | Purpose |
|---------|------|---------|
| Dev server | 8000 | Static file server for Gossamer webview |
| ECHIDNA | 9000 | Theorem prover dispatch (mock: `deno task mock:echidna`) |
| VeriSimDB | 8080 | 8-modality versioned database |
| BoJ server | 7700 | Cartridge server and protocol gateway |
| TypeLL | 7800 | Type verification kernel |

## License

- **Code** (all original source files): `MPL-2.0`
- **Documentation** (prose `.adoc` / `.md`): `CC-BY-SA-4.0`
- Licence texts live in `LICENSES/`; GitHub detects the repo as MPL-2.0 from the root `LICENSE`.
- Quantum-Safe Provenance specification: `EXHIBIT-B-QUANTUM-SAFE.txt` (additive supplement, MPL-2.0).

(Estate policy: sole-owner repos are MPL-2.0; the prior `PMPL-1.0-or-later`
declaration is superseded. NOTE for agents: the **Palimpsest Plaza** panel
(`panel-clades/clades/plaza/`, `src/**/Plaza*`, `src-gossamer/src/plaza/`)
references PMPL as a *feature subject* — a PMPL-adoption/compliance hub. Those
PMPL strings are intentional product content, NOT this repo's licence; do not
sweep them.)

## Asking the owner

Put every question that needs the owner's decision through the selector
(the AskUserQuestion tool), not as prose at the end of a report. Batch up to
four per call, offer concrete options with the recommended one first, and say
what each option would cause.
