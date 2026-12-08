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

## Next (in order)
1. **Terminal output like `bat`**: a framed header (headword, IPA, direction), a gutter with section letters and sense numbers, wrapping to the terminal width with hanging indents, and the overview cards in the same frame. `--style full|plain`; piped output stays plain. Uses the terminal's 16-colour palette, so terminal themes (Omarchy themes included) apply.
2. **Shell completions and a man page** (`clap_complete`, `clap_mangen`), installed by the PKGBUILD.
3. **Publish `qamus` to the AUR** once account registration reopens (v0.1.1 PKGBUILD and .SRCINFO are ready).
4. **Omarchy / Hyprland / Walker integration** (`qamus-omarchy`): a Walker (Elephant) provider and a "look up selected text" keybind, both consuming `--json` v2.
5. **`qamus-bin` on the AUR**, built from GitHub Releases by CI (x86_64 and aarch64), so installing takes seconds instead of a source build.
6. **TUI** (ratatui): `qamus tui` (or bare `qamus`), with search, results and history panes. History and favourites tables are shared later with the GTK app. Prefix search and autocomplete (FTS5).
7. **GTK4 app** (`qamus-gtk`, `crates/gtk`, gtk4-rs / relm4) reading the same pack. Native bidi. AUR package, desktop file, icon and AppStream metadata.
8. **Flathub** for the GTK app.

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
- Native-language definitions from fr.wiktionary (a different page structure; needs its own importer).
- Smarter sense matching for Tatoeba pairs, for example using `_dis1` or embeddings.
