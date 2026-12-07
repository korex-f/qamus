# Roadmap

## Phase 1: core + CLI ✅ (this release)
- Cargo workspace, CI (fmt, clippy `-D warnings`, test), dual MIT/Apache-2.0.
- `qamus-core`:
  - Wiktionary REST definitions and wikitext translations, through a `Source` trait.
  - SQLite cache with TTL and negative caching, using a Kaikki-ready schema.
  - Arabic normalization: diacritics-insensitive search, with opt-in letter folding.
- `qamus` CLI: `lookup`, `translate` (EN → FR/AR), `cache stats|clear`. Pretty output that is RTL-safe, plus a stable `--json` contract.
- Draft AUR PKGBUILD for `qamus`.

## Phase 2: TUI (ratatui)
- `qamus tui` (or bare `qamus` with no args): a search box, a results pane, and a history pane.
- History and favourites tables (new migration), shared later with the GTK app.
- Prefix search and autocomplete from the cache (FTS5 migration).

## Phase 3: Omarchy / Hyprland / Walker → `qamus-omarchy`
- Walker (Elephant) provider backed by `qamus lookup --json`.
- Hyprland keybind for "look up selected text": `wl-paste --primary | qamus …`, shown in a popup or notification.
- `integrations/` directory; AUR package `qamus-omarchy` that depends on `qamus`.

## Phase 4: GTK4 app → `qamus-gtk`
- `crates/gtk` (gtk4-rs / relm4). Native bidi; history and favourites come from the same SQLite file.
- AUR package `qamus-gtk`; desktop file, icon, AppStream metadata.

## Phase 5: offline Kaikki packs
- `qamus data install en|fr|ar` downloads Kaikki.org (wiktextract) JSONL and imports it into the existing schema as `kind='offline'` sources.
- Restores usage labels/tags, forms and pronunciations, and provides far richer EN↔FR / EN↔AR translations, including the reverse AR/FR → EN direction via `translations_rev`.
- Offline-first source ordering, so the network is only used when a pack has no entry.
- `qamus data list|remove`.

## Phase 6: distribution
- `qamus-bin` on the AUR, built from GitHub Releases by CI (x86_64 and aarch64 binaries).
- Flathub for the GTK app.
- Shell completions and a man page (`clap_complete`, `clap_mangen`).

## Ideas (unscheduled)
- More languages. Adding one is a new `Lang` variant plus a test, since the schema is language-agnostic.
- Native-language definitions from fr.wiktionary / ar.wiktionary (different page structure; needs its own `Source`).
- Arabic root search (needs Kaikki's root data).
