# Roadmap

Scope: an English↔French contextual bilingual dictionary (Oxford-Hachette style) with a Spotlight-like overview. Kaikki offline packs are the primary source, with Tatoeba examples. Wiktionary REST is a definitions-only fallback. Languages are data-driven. See AGENTS.md for the design.

## Done
- **Phase 1: online REST CLI.** Cargo workspace, CI, dual MIT/Apache-2.0. `qamus-core` with a `Source` trait, Wiktionary REST and wikitext translations, and a SQLite cache with TTL. `qamus` CLI with `lookup`, `translate`, `cache stats|clear` and a stable `--json` contract. Draft AUR PKGBUILD.

## Now (revised plan, steps 0–7)
- [x] 0. Docs: CLAUDE.md (now AGENTS.md) and ROADMAP.md describe the new scope.
- [x] 1. Core refactor: `LangCode`, generic normalization, remove the Arabic, bidi, `--fold` and wikitext code, slim the REST cache (migrations restart at 0001).
- [x] 2. Pack schema, models and reader: `BilingualEntry` / `Overview` assembly from SQLite, tested on a tiny hand-built pack.
- [x] 3. `crates/pack` (`qamus-pack`) Kaikki importer, tested on trimmed real fixtures (run, courir, maison, course, passer).
- [x] 4. Tatoeba import and example matching, with tests.
- [x] 5. CLI: `qamus run` overview, OH renderer, pager, `--fr/--en/--def`, `--about`, `data install|list|remove`, JSON v2.
- [x] 6. Real build: download the dumps (about 600 MB), build and measure the en-fr pack, add a manual-dispatch `build-pack.yml` that uploads the Release asset.
- [x] 7. README: install, attribution, sizes.

## Done in v0.1.2
- Terminal output like `bat`: a framed layout with a gutter, wrapped to the terminal width, using the 16-colour palette (`--style full|plain|auto`, `QAMUS_STYLE`).
- Shell completions (bash, zsh, fish) and a man page, installed by the PKGBUILD.

## Done in v0.1.3
- Release binaries: static Linux musl (x86_64, aarch64) and macOS (arm64, x86_64) tarballs, `.deb`, `.rpm` and `SHA256SUMS` on every `v*` tag (`.github/workflows/release.yml`).
- Homebrew tap: `brew install korex-f/tap/qamus` (https://github.com/korex-f/homebrew-tap), tested on macOS and Linux by the tap's own workflow.

## Done in v0.1.4
- `qamus suggest` (prefix suggestions ranked by popularity) and `--offline` / `QAMUS_OFFLINE`.
- Nix flake (`nix run github:korex-f/qamus`), checked by `.github/workflows/nix.yml`.
- Omarchy shell plugin, now its own repo: https://github.com/korex-f/qamus-shell (plugin id `io.github.korex-f.qamus`): an overlay with suggestions and an offline preview, a "look up selected text" key, a copy-a-word card under the pointer, and a Recent list (history). It talks to qamus only through `qamus suggest` and `qamus <word> --offline --json`, so that JSON contract must stay stable. Omarchy 4 replaced Walker, so no Walker/Elephant provider is planned.

## Done since v0.1.4
- v0.1.5: "did you mean" (fuzzy suggestions and not-found hints). v0.1.6: `--stdin` for `lookup` and `suggest`.
- qamus-shell listed on the Omarchy marketplace (approved and verified 2026-12-10).
- `qamus tui` (or bare `qamus` in a terminal): a full-screen offline dictionary with live suggestions, overview / bilingual / definition views and a shared history file (`$XDG_STATE_HOME/qamus/history.json`, `qamus_core::history`).

- Pronunciation audio (v0.1.8): Wikimedia Commons recordings listed in the pack (optional `audio` table, pack schema stays 1), `audio[]` in the JSON, `qamus <word> --say [--accent]`, Ctrl+S in the TUI; files are downloaded on demand and cached in `$XDG_CACHE_HOME/qamus/audio/`.

## Next
- qamus-shell 0.9.0 (pronunciation play key, card fix) is in marketplace verification (omacom/omarchy-plugin-marketplace#17820).
- Otherwise maintenance: pack rebuilds when Kaikki/Tatoeba move on, fixes, small features. The TUI and the Omarchy plugin are the front-ends.

## On hold
- **GTK4 app** (`qamus-gtk`, `crates/gtk`, gtk4-rs / relm4) reading the same pack, with native bidi, desktop file, icon and AppStream metadata; then **Flathub**. Shelved 2026-12-11: the TUI and the Omarchy plugin cover the use cases for now. `qamus_core::history` is already shared, so the app can pick it up later.
- **AUR:** `qamus` (the v0.1.2 PKGBUILD and .SRCINFO in `packaging/aur/qamus` are tested) and `qamus-bin` (from the release binaries), once AUR account registration reopens.
- **crates.io** (`cargo install qamus`), Fedora COPR, openSUSE OBS; official Debian/Fedora packages only on demand.

## Future languages
Adding a language means building a pack and adding a `languages` row, with no code rewrite.

### Arabic (first)
Phase 1 had Arabic support that was removed in the scope change. It lived in git history before this change: see commit d9e8245 "feat(core): data model and Arabic normalization" and 7ff1008 (opt-in folding with variant spellings). What to bring back:
- **Tashkeel stripping.** Covered by the generic combining-mark stripping (harakat are combining marks). **Tatweel** (U+0640) needs a per-language rule.
- **Opt-in letter folding** (أ/إ/آ/ٱ→ا, ى→ي, ة→ه), because it can change meaning, plus `fold_variants`, which expands a folded query back into plausible canonical spellings (initial ا→أ/إ/آ, final ه→ة, final ي→ى, at most 8), since titles keep the canonical letters.
- **FSI/PDI bidi isolation** (`isolate_rtl`) for plain-text terminal output (CLI, TUI). GUIs must not use it, since toolkits do their own bidi.
- **The `--fold` flag** (and `--no-bidi`).
- **MSA `ar` only.** Dialects are excluded.
- Arabic root search needs Kaikki's root data.

### Others
Any language with Kaikki coverage, once its pack and `languages` row exist.

## Ideas (unscheduled)
- From other Omarchy dictionary plugins: save words to a vocabulary list exportable to Anki; "did you mean" (closest spellings when a word is not found, in core); a bar widget for the overlay (maybe a word of the day); OCR lookup of a screen region (tesseract).
- Native-language definitions from fr.wiktionary (a different page structure; needs its own importer).
- Smarter sense matching for Tatoeba pairs, for example using `_dis1` or embeddings.
