# qamus: notes for contributors and coding agents

qamus is an English↔French contextual bilingual dictionary for Linux, written in Rust. Entries follow the Oxford-Hachette layout (EN→FR and FR→EN), and `qamus run` gives a Spotlight-like overview. Data comes mainly from an offline `en-fr` data pack built from Kaikki (wiktextract) and Tatoeba. The Wiktionary REST API is an online fallback for definitions only. It ships as distro packages (AUR first). Desktop integrations (Omarchy, Hyprland, Walker) are optional add-ons. See ROADMAP.md for the plan.

Status markers: "(planned, step N)" refers to the execution-order steps in ROADMAP.md ("Now"). Anything without a marker exists in the repo today. Today that means the language-agnostic core, the pack schema and reader, the Kaikki importer (`qamus-pack build`), pack install (`qamus data`), the CLI over packs with the REST definition fallback (`qamus <word>`), `qamus cache`, the pack build script and workflow, the README, and the TUI (`qamus tui`); steps 0 to 7 are done. The `packs` release is published (first build 2026-12-08, by the `build-pack.yml` workflow).

## Overview and architecture

```
crates/core   qamus-core (lib)  models, pack reader (SQLite), entry/overview assembly,
                                REST fallback source, normalization, pack install
crates/cli    qamus (bin)       argument parsing and rendering only (OH layout, bat-style frame, overview cards, pager,
                                full-screen TUI in tui/ behind the default-on `tui` feature)
crates/pack   qamus-pack (bin)  streaming Kaikki + Tatoeba importer that builds the en-fr pack
                                (Kaikki: step 3; Tatoeba: step 4). NOT shipped to users.
packaging/aur/<pkg>/            PKGBUILDs (qamus now; -bin, -gtk, -omarchy later)
(separate repo)                 github.com/korex-f/qamus-shell is the Omarchy shell plugin (QML overlay, copy lookup, history). It talks to qamus only
                                through `qamus suggest` and `qamus <word> --offline --json`, so the JSON contract must stay stable for it.
```

**Rule: no lookup or assembly logic in front-ends.** Core returns a fully structured `BilingualEntry`, `DefinitionEntry` or `Overview`, and front-ends only render it. Normalization, fallback order, caching, language detection, sense grouping and example matching all live in core (or in the importer, at build time). If a front-end needs something, add it to core.

Where data lives:
- Packs: `$XDG_DATA_HOME/qamus/packs/<name>.sqlite` (default `~/.local/share/qamus/packs/`). These are data, not cache.
- macOS uses the same XDG-style paths (`~/.local/share/qamus`, `~/.cache/qamus`), not `~/Library`; there is no OS-specific path code.
- History: `$XDG_STATE_HOME/qamus/history.json` (default `~/.local/state/qamus/`), written by the TUI through `qamus_core::history`.
- REST cache: `$XDG_CACHE_HOME/qamus/cache.sqlite3` (default `~/.cache/qamus/`). Definitions only, with a TTL: one `rest_cache(source, title, status, fetched_at, entries JSON)` row per title (`crates/core/migrations/cache/0001_init.sql`). The key's `source` is `Source::cache_key()` (`wiktionary:en,fr`), so the set of languages read is part of it. `paths::data_dir()` gives the data root for packs.

Data flow for a query:

1. **Normalize.** Build the candidate keys: exact, then NFD + strip combining marks + lowercase.
2. **Pack lookup.** Match `headwords(word_norm, lang)` in each installed pack. The source language is auto-detected from where the headword exists. A word found in both languages (for example "course") yields results for each.
3. **REST fallback.** Only if no pack is installed or the pack has no entry. Definitions only, through the cache (a fresh row is served as is; not-found results are cached negatively; a stale row is served with `stale: true` when offline or rate limited).

### REST source (`core/src/source/wiktionary.rs`)

- `GET https://en.wiktionary.org/api/rest_v1/page/definition/{title}`. The response is JSON keyed by language code. 404 means not found. Glosses are in English because this is en.wiktionary.
- Known upstream limit: the REST API drops usage labels ("transitive" arrives as an empty span).
- HTTP: `ureq`, blocking.
  - **Every request must send `wiktionary::USER_AGENT`** (Wikimedia policy: descriptive, with a contact URL).
  - Timeouts are 5s connect and 15s total.
  - 429 (or 503 with Retry-After) maps to `RateLimited`; network failures map to `Offline`. There is no automatic retry loop.
- Sense-level translations from wikitext are gone (removed in step 1). Kaikki supersedes them.

## Languages

The design is language-agnostic. Nothing in code is hard-coded to en/fr, apart from the named default `DEFAULT_LANGS` and the built-in fallback name table.

- `LangCode(String)` replaces the old `Lang` enum. It is a validated BCP-47-like code.
- Names and text direction come from the pack's `languages` table (`code, name, native_name, direction ltr|rtl`), plus a small built-in fallback list (`lang_name`, `native_name`) for when no pack is installed.
- `--fr`, `--en` (and any later `--xx`) are rewritten to `--to xx` by the `normalize_args` pre-pass, but only when the code is in an installed pack. No per-language flags exist in clap.
- Search normalization is generic: exact match first, then NFD + drop combining marks + lowercase ("eleve" finds "élève"). Implemented by `normalize::strip_diacritics` / `search_key` with `unicode-normalization`. Anything language-specific (for example tatweel) would be per-language config in the `languages` row or code, not global.
- Adding a language means building a pack and adding a `languages` row, with no code rewrite. See ROADMAP.md "Future languages".

## Data sources (verified 2026-12-07)

Items marked UNVERIFIED were not confirmed against primary sources.

### Kaikki (wiktextract output of en.wiktionary)

Dump: enwiktionary 2026-10-01, extracted 2026-10-30. Updated about weekly.

| file | size |
|---|---|
| `https://kaikki.org/dictionary/English/kaikki.org-dictionary-English.jsonl` | 3.43 GB (.gz 534 MB), about 1.8M entries |
| `https://kaikki.org/dictionary/French/kaikki.org-dictionary-French.jsonl` | 593 MB (.gz 59 MB), about 461k entries |
| `https://kaikki.org/dictionary/raw-wiktextract-data.jsonl.gz` (all languages) | 3.08 GB gz |

- "English" and "French" mean the language of the **headword**, with glosses in English. (The fr.wiktionary edition at `downloads/fr/fr-extract.jsonl.gz` is a different thing and is not used.)
- Format: one JSON object per line, UTF-8. The largest line seen is 325 KB ("run", verb). Entry order is Wiktionary page id, not alphabetical, and the head of the English file has very large entries.
- The per-language files are marked **deprecated ("will be removed in the near future")**, but only they carry sense-level `translations` and `senses[].id` (the postprocessed format). The raw all-language dump is the recommended processing input. The importer accepts both, filtering the raw dump by `lang_code`. That the raw dump has the same record schema is UNVERIFIED until the importer is built. The older per-word pages (`.../meaning/<c>/<c2>/<word>.jsonl`) use a flat format with no sense ids, no sense-level translations and no `_dis1`. Do not use them as fixtures.
- Lemmas: about 890k English lemmas (about 50% of English entries; the rest are inflected-form stubs) and about 100k French lemmas (about 22% of French entries, by the category count; 38% in a line sample). About 73k English pages have French translation tables (about 8% of English lemmas).

Fields the importer reads (everything else, such as etymology, audio URLs, categories and descendants, is never materialised):

- **Top level:** `word`, `pos`, `lang_code`, `etymology_number` (only present when there is more than one etymology), `head_templates[].expansion` (for example "maison f (plural maisons)"), `forms[]`, `sounds[]`, `senses[]`, `translations[]` (English entries), `synonyms[]`.
- **`forms[]`:** `{form, tags[], source?}`. Useful tags: `past`, `participle`, `present`, `plural`, `feminine`. Drop rows whose tags contain table-tags, inflection-template or multiword-construction. French verbs carry about 62 conjugation rows with `source: "conjugation"`.
- **`sounds[]`:** `{ipa, tags[]}`. `ipa` and audio live in separate objects. English tags are accents such as `Received-Pronunciation` and `General-American`; one IPA often carries both. French IPA has no accent tags.
- **`senses[]`:**
  - `glosses[]`: the first items may be parent glosses; **the last item is the sense's own text**. `raw_glosses` is the same with the leading label.
  - `tags` (grammar and register: transitive, intransitive, slang, colloquial, figuratively, obsolete, rare, feminine, masculine, invariable, `in-plural`...), `raw_tags` (unnormalised labels), `topics` (domain: nautical, sports, ...), `qualifier` (free text label).
  - `examples[]`: `{text, type: "example"|"quotation", translation?, english?, ref?}`. `ref` appears only on quotations. `translation` equals `english` in samples.
  - `synonyms[]` (`{word, sense?, tags?}`), `id` (opaque string, **postprocessed format only**; for example `en-run-en-verb-4acunXz3`).
  - `translations[]` (postprocessed format only).
- **`translations[]`** (on English entries, at sense level or at top level): `lang_code` (`code` duplicates it), `word` (absent on some note-only rows), `sense` (the trans-top label, for example "to move quickly on two feet"), `tags` (gender: `masculine`, `feminine`, `plural`, combinations, occasionally `informal`), `note` (free text), `roman`. In the postprocessed format, `_dis1` is a space-separated list of per-sense scores, one number per sense. It is **undocumented: treat it as a heuristic.**

Facts that shape the design:

- **Translations link to senses only by containment** (the object sits inside `senses[i].translations`, with no id reference) **or by gloss text** (`translations[].sense`). The `sense` label is not equal to the sense's glosses (2 of 12 equal on "run"), and `senseid` never matches it.
- **Attachment is partial.** On "run", 8 of 12 French rows are sense-attached. Even "to run" = courir is left top-level, with `_dis1` pointing at the right sense. Over a prefix sample, 88% of French translations were attached.
- **English examples never carry French** (0 of 1,989 random and 6,861 prefix examples). The few `translation`/`english` values on English entries are modern-English renderings of archaic quotes, with some junk.
- **French examples usually carry English** (about 80%: 4,205 of 5,105 in the prefix sample, 357 of 451 random).
- French sense glosses are short English equivalents ("house", "to run"), which is what makes the reverse index work.
- Gender appears both in sense tags and in the `head_templates` expansion.
- Wiktionary text is CC BY-SA 4.0 and GFDL. Entries may embed third-party quotations (`type: "quotation"`) under other terms.

### Tatoeba (sampled from the 2026-12-05 export; exports refresh every Saturday)

Base URL `https://downloads.tatoeba.org/exports/per_language/`:

| file | size (bz2) | columns (TSV) |
|---|---|---|
| `eng/eng_sentences_detailed.tsv.bz2` | 35 MB | `id, lang, text, username, date_added, date_last_modified` (username and dates may be `\N`; 44,409 English sentences have no username) |
| `fra/fra_sentences_detailed.tsv.bz2` | 15 MB | same |
| `eng/eng-fra_links.tsv.bz2` | 2.7 MB | `eng_id, fra_id` (direct links only) |

- 2,042,529 English and 732,812 French sentences. **445,361 eng-fra links** (444,854 resolve to existing rows; 339,147 distinct English and 381,617 distinct French sentences; 72,038 English sentences have more than one French translation).
- The CC0 subsets do not intersect as pairs (0 CC0-only pairs). Do not rely on them.
- Licence is CC BY 2.0 FR with per-author credit. See Licensing.

## What the data can and cannot give the OH layout

| OH element | Status | Where it comes from |
|---|---|---|
| Headword + IPA, BrE/AmE | mostly | `sounds[].ipa` with tags `Received-Pronunciation` / `General-American`. Often one IPA carries both tags, so we show one transcription. French IPA has no tags. |
| POS sections A, B, C | yes | Kaikki `pos`. Verb senses are split into **transitive** and **intransitive** sections using sense tags. Senses tagged `in-plural` become "plural noun". |
| Verb forms (pret ran, pp run) | yes | `forms[]` tags `past`, `past`+`participle`. Template and table noise is dropped. |
| Numbered senses + sense indicator | yes, EN→FR | The translation-block label (`translations[].sense`) becomes the indicator, which is OH's role for it. |
| Translations with gender | yes | Translation tags `masculine`/`feminine`/`plural` → m/f/pl. |
| Register labels (informal, figurative) | English side only | English sense `tags`. French-side register is almost absent (1 in 218 translations). |
| Domain labels (Theatre, Sport) | when attached | `topics[]` of the English sense the translation is attached to (88% of French translations in samples), but **not** "courir" for run. |
| Collocates / subject markers `[race, distance]` | **not in data** | No structured field exists. An **experimental heuristic** pulls the parenthetical object from the attached English gloss ("To cover **(a course or a distance)** by running" → `[a course or a distance]`). It is clearly marked and can be turned off. |
| ▸ example + translation, EN→FR | derived | English senses never carry French. Examples come from (1) French entries whose English gloss is the headword ("courir: to run" → its French examples with English translations) and (2) Tatoeba pairs. |
| ▸ example + translation, FR→EN | yes | French `examples[]` with `translation`/`english` (about 80% have one). |
| Synonyms (overview card) | yes | Sense-level and top-level `synonyms[]`. |

**Coverage is the honest limit.** "run" has 112 English senses but only 12 French translations. EN→FR is therefore enriched by **reverse glosses**: every French lemma whose English gloss item equals the headword ("course: run, running; race") contributes a translation, with that French sense's examples. These form their own numbered senses, marked "(from French entries)", grouped by POS. This is what gives "run → course f" with real example pairs.

## Pack schema (v1, implemented)

File: `crates/core/migrations/pack/0001_init.sql`, exposed as `qamus_core::PACK_SCHEMA_SQL` (and `PACK_SCHEMA_VERSION = 1`) so the importer creates packs with the identical schema. The file ends with `PRAGMA user_version = 1`; `Pack::open` opens read-only and rejects a pack whose `user_version` or `pack_meta.schema` differs (`Error::PackSchema{found, supported}`). Entry → pos_section → sense / translation group → example, plus provenance.

| table | purpose |
|---|---|
| `pack_meta(key, value)` | Required keys: `name` ('en-fr'), `schema` ('1'), `version`, `built_at`, `sources` (JSON), `license`, `attribution`. |
| `languages(code, name, native_name, direction)` | Language names and `ltr`/`rtl`, so nothing is hard-coded. |
| `headwords(id, lang, word, word_norm)` | One per (lang, word); `word_norm = normalize::search_key(word)`; index `(word_norm, lang)`. |
| `form_index(form_norm, headword_id, tags)` | Inflected form → lemma ("ran" → run, "maisons" → maison); `form_norm` is a `search_key`. Lookup tier `MatchKind::Inflection`. |
| `pos_sections(id, headword_id, ord, pos, pos_label, etym_no, head, ipa JSON, forms JSON)` | One Kaikki line. `pos_label` is 'verb' / 'transitive verb' / 'plural noun'. `ipa` is `[{ipa, accents}]` (the reader normalizes accents to BrE/AmE). `forms` is `[{form, tags}]`. |
| `senses(id, section_id, parent_id, ord, gloss, labels JSON, domains JSON, qualifier, kaikki_id)` | Monolingual definition (for French entries the English gloss is the translation). `parent_id` builds the sub-sense tree. |
| `translations(id, section_id, sense_id, group_ord, ord, indicator, target_lang, word, word_norm, gender, labels JSON, note, collocates JSON, origin, origin_sense_id)` | One equivalent. Rows of a section with the same `(target_lang, group_ord)` form one numbered sense; `indicator` is the OH sense indicator. `sense_id` is the attached source-language sense (its labels/domains are merged into the group). |
| `examples(id, sense_id, translation_id, section_id, ord, text, text_lang, translation, source, matched, tatoeba_id, author, tatoeba_tr_id, tr_author)` | Example pairs with provenance. `tatoeba_id`/`author` belong to `text`, `tatoeba_tr_id`/`tr_author` to `translation` (Tatoeba pairs only). |
| `synonyms(section_id, sense_id, word)` | Synonyms for the overview card. |

Indexes: `headwords(word_norm, lang)`, `translations(section_id, target_lang, group_ord, ord)`, `translations(word_norm, target_lang)` (reverse lookup), `examples(sense_id | translation_id | section_id)`, `pos_sections(headword_id, ord)`, `senses(section_id, ord)`, `synonyms(section_id)`.

`translations.origin`:
- `table`: from an English entry's translation table.
- `reverse_gloss`: derived from a French entry whose English gloss equals the headword; the importer stores it on the English headword's section of the same POS, with `origin_sense_id` = the French sense.
- `gloss`: the FR→EN direction. A French entry's English glosses become `translations` rows with `target_lang='en'`, one group per French sense; the indicator is the qualifier or parenthetical.

Both directions therefore read uniformly: a bilingual entry is sections → translation groups (by `group_ord`) → items, plus examples.

`examples.matched`: `sense` (attached to a sense), `translation` (attached to a translation), `headword` (section-level only, the "more examples" pool; `translation_id` and `sense_id` NULL). An example attaches via `translation_id`, `sense_id`, or only `section_id`.

Reader assembly rules (`crates/core/src/pack.rs`):
- `Pack::find(query, lang)` tries, in order, exact word, lowercased word, `word_norm = search_key(query)`, then `form_index`; it returns every language of the first tier that has hits.
- `bilingual(hit, target)`: sections in `ord` order; per section, translations to `target` grouped by `group_ord`. A group's labels/domains are those of its attached `sense_id`s plus the first row's own labels (deduplicated; items keep their own labels). Collocates and origin come from the group's first row. Examples of a group are the translated pairs (`translation` non-NULL) attached to any of its translations via `translation_id`; sense-matched examples are not shown in bilingual entries (they belong to `definition()`). Sections without translations are omitted and the entry is `None` when none remain. `more_examples` = section-level `headword` examples.
- `definition(hit)`: sense tree via `parent_id`, examples by `sense_id`, synonyms per section (deduplicated).
- `overview(hits, query, targets)`: per hit a Definition card (first 2 top-level senses across sections), a Synonyms card (at most 8), and a Translation card per target language that has translations (first 2 groups); `more` holds `--<lang>` hints and `--def`.
- Pronunciations are the union of the sections' IPA, deduplicated, in order.
  Then reduced (`reduce_pronunciations`): phonemic `/…/` entries before phonetic `[…]`; an entry is kept only if it covers an accent (BrE, AmE, ...) not covered by one already kept, and shows only those new accents; when no entry has an accent tag (French, untagged English), at most 3 untagged ones are kept.
- Labels are display-normalised (`crates/core/src/labels.rs`, `labels::display(raw, View)`); the pack keeps the raw Kaikki tags. Dropped everywhere: junk (`by-personal-gender`, `morpheme`, `relational`, `ambitransitive`, `alternative`, anything containing `-of`) and lone qualifier adverbs (`usually`, `often`, `sometimes`, `also`, `especially`, `broadly`, ...). Dropped in bilingual entries and overview cards only: grammar tags (`countable`, `uncountable`, `not-comparable`, `plural-normally`, `attributive`, `singular`) and gender tags (`masculine`/`feminine`/`neuter`, already shown as gender); `definition()` keeps grammar tags. `-` becomes a space (`North-America` → `North America`), case is kept, duplicates are removed. The drop lists are named consts in `labels.rs`.
- Domains are display-normalised too (`labels::display_domains`, every view): `-` becomes a space, case-insensitive duplicates are removed (first spelling wins), and a domain equal (ignoring case) to one of the group's/sense's displayed labels is dropped. Data case is kept (the CLI title-cases).
- Translation indicators that are placeholders are absent (`labels::indicator`): empty, or (trimmed, case-insensitive) "translations", "translation" or "see translations" (Wiktionary's default trans-top text; 7,525 rows in the real pack).
- `Dictionary::with_packs`; `bilingual(query, target, lang)` searches packs only (prefers a hit whose language differs from the target; `Error::NoPack` when none are installed). `definition(query, lang)` tries the packs, then the REST source (converted to a `DefinitionEntry` with `source: "wiktionary"` and `provenance`). `overview(query, lang)` falls back to a single REST Definition card when no pack has the word, with `notice` set when no pack is installed at all. `Dictionary::with_refresh` bypasses the REST cache. `Dictionary::offline(true)` (CLI `--offline`, env `QAMUS_OFFLINE=1|true`, the flag wins) never touches the REST source: `overview`/`definition` read packs only, a word no pack has is `None`, and with no pack installed they fail with `Error::NoPack` (so no notice card).
- `Pack::suggest(prefix, lang, limit)` / `Dictionary::suggest` (`Error::NoPack` without a pack): key = `search_key(prefix)` (empty gives no suggestions); limit clamped to 1..=50. Tiers in order, deduplicated by (word, lang): `exact` (`headwords.word_norm = key`), `inflection` (lemma of `form_index.form_norm = key`), `prefix` (`word_norm > key AND < key||U+10FFFF`, an index range scan on `headwords_norm`), then capitalised lemmas reached through an inflection (`inflection` again). **Popularity ranking** (no schema change): within each tier, order by the headword's example rows (via its `pos_sections`, Tatoeba pairs track frequency), then its translation rows, then length, then word. Unless the typed prefix starts with a capital, headwords starting with an ASCII capital (proper nouns) rank after the others in their tier, and a capitalised lemma reached through `form_index` comes after all prefix matches. The prefix tier is two-stage to stay fast (about 25 ms worst case for 1 to 3 letters on the real slim pack): the 800 shortest headwords (lowercase first) of the index range are ranked by popularity (`SUGGEST_CANDIDATES`). The original-case `word` is returned. Across several packs the results are merged stably by tier (a single pack keeps its own order).
- `Pack::fuzzy(query, lang, limit)` / `Dictionary::fuzzy` (`Error::NoPack` without a pack; "did you mean"): key = `search_key(query)`; keys under 3 chars give none; limit clamped to 1..=50 (CLI not-found shows 5). Candidates are headwords whose `word_norm` is within Damerau-Levenshtein distance (optimal string alignment, on chars, `normalize::bounded_distance`) 1 for keys of 3 to 4 chars, 2 for 5 or more; distance 0 is excluded (a hit is a lookup). Works on schema v1: one scan of `headwords` restricted by `length(word_norm)` in SQL (no index on it; about 20 ms for 96k rows), bounded distance in Rust (stack rows, early exit), then the popularity ranking (`POP`) only for the nearest `FUZZY_CANDIDATES` (300). Order: distance, capitalised last (unless the query starts with a capital), popularity, length, word. Measured on the real slim pack (release, warm): 20 to 55 ms; the first call after a cold start up to about 120 ms. `Dictionary::suggest` falls back to fuzzy only when the exact/inflection/prefix tiers are all empty (`matched: fuzzy`). Manual timing: `cargo test -p qamus-core --release fuzzy_bench -- --ignored --nocapture`.

Design rationale:
- A `pos_section` is exactly one Kaikki line (word + pos + etymology).
- EN→FR comes from the English side's `translations`. FR→EN comes from French entries' senses (`origin='gloss'`). Both render through the same OH layout.
- `origin` and `matched` make every heuristic visible to the UI and to JSON.
- Tatoeba `author` and `tr_author` are kept per sentence (CC BY 2.0 FR needs per-author credit); an author recorded as `\N` is NULL. Empty JSON arrays (labels, domains, collocates, ipa, forms) are stored as NULL, never `"[]"`.

## Importer (`crates/pack`: Kaikki in step 3, Tatoeba in step 4)

Command: `qamus-pack build --en <file> --fr <file> --out <pack.sqlite> [--name en-fr] [--version <kaikki dump date>] [--no-collocates] [--full] [--limit N] [--tatoeba-dir <dir>] [--tatoeba-date <date>] [--tatoeba-max-df <fraction>]`. Inputs are `.jsonl` or `.jsonl.gz` (by extension). `--limit` caps lines per input. It prints per-input counters (read, kept, form-of, malformed, other language), rows per table, translations by origin, time and the bytes-in/bytes-out ratio.

- **Streaming.** `BufReader::lines()` over a file or `flate2::GzDecoder`, one `serde_json::from_str` per line into lean `#[derive(Deserialize)]` structs (`kaikki.rs`, `#[serde(default)]`, `null` = absent, unknown fields skipped). Memory is O(one line) plus the headword map, the French reverse index and a temp table of form-of stubs. Malformed lines (bad JSON, invalid UTF-8, a truncated last line) are counted and skipped. `PRAGMA journal_mode=OFF; synchronous=OFF`, a commit every 5,000 lines, then `ANALYZE` and `VACUUM`. `pack_meta`, `languages` (en, fr) are written at the end. `flate2` belongs to the pack crate only (the workspace `ureq` has `default-features = false` so the CLI does not pull it in either).
- **Pass order:** French, then English, then Tatoeba (only with `--tatoeba-dir`). Form-of stubs from both are resolved after English.
- **Lines kept:** only `lang_code` "en" / "fr". A line is a **form-of stub** when it has senses and every sense has `form_of`, `alt_of` or a `form-of`/`alt-of` tag. A stub creates no headword. Its (form, lemma word(s) from `form_of[].word`/`alt_of[].word`, first sense's tags) go to a temp table and, at the end, to `form_index` where the lemma exists as a headword.
- **Lemma line:** one `headwords` row per (lang, word) (`word_norm = search_key`), one `pos_sections` row per line (per split section for English). `head` is `head_templates[0].expansion`. Forms: rows tagged `table-tags`, `inflection-template`, `class`, `multiword-construction`, `romanization`, and forms "-" are dropped. Every other form (including conjugation rows) goes to `form_index` (first row's tags win; the headword's own spelling is skipped). The section's displayed `forms` exclude rows with a `source` (conjugation/declension tables) and alternative/dialectal/obsolete variants; verbs show only past, participles and third-person singular. Rows are deduplicated by (form, tags), then by form for display (tags merged: "ran" shows once as past participle).
- **Senses:** `gloss` is the last item of `glosses`. Where `glosses` carries parent text ("To move swiftly." above "To go at a fast pace"), a parent sense is synthesized once per section so `parent_id` builds the tree (a later sense whose gloss path extends an earlier sense's attaches to it). `labels` are the tags minus `NOISE_SENSE_TAGS` (form-of, alt-of, in-plural, ...); on nouns also minus masculine/feminine/neuter; on a transitive/intransitive split section the defining tag is dropped. `domains` = `topics`. At most 3 non-quotation examples per sense.
- **French (pass 1):**
  - `pos_label` of a noun is "masculine noun"/"feminine noun"/"noun" from the masculine/feminine sense tags, else the head expansion ("maison f (...)"). IPA: all `sounds[].ipa`, deduplicated.
  - **FR→EN translations (`origin='gloss'`)**: each sense with a gloss is one group (`group_ord` in section order). Items are the gloss split on `;` and `,` at parenthesis depth 0 (a leading "to " is kept). `indicator` is the qualifier, else the joined `raw_tags`, else a leading "(…)" removed from the gloss. Labels are the sense labels.
  - **French examples** are one row each with `sense_id`, `section_id` and the sense's text_lang `fr`. When the example has a translation (`english` or `translation`) and the sense has gloss items, the row also gets `translation_id` of the group's first row and `matched='translation'` (this is what `bilingual()` shows); otherwise `matched='sense'` (shown by `definition()` only).
  - **Reverse-gloss index (memory):** for each item, key = lowercase item without a leading "to "/"a "/"an "/"the " (items with parentheses or more than 5 words are skipped). Value: French word, pos, gender, sense id, the other items of the sense, labels, and up to 2 translated examples.
- **English (pass 2):**
  - **IPA:** sounds with `ipa`. `Received-Pronunciation`/`UK` map to BrE, `General-American`/`US` to AmE. If any BrE/AmE transcription exists only those are kept (accents merged, BrE first), else the first transcription with its raw tags.
  - **POS split:** verb senses go to `transitive_verb`, `intransitive_verb` or `verb` (both or neither tag) and nouns' `in-plural` senses to `plural_noun`. Sections are ordered by first appearance and each carries the line's IPA and forms.
  - **Table translations (`origin='table'`), French only (`lang_code`/`code` == "fr"):** a sense-level translation attaches to its sense and section. A top-level translation uses `_dis1`: if the number of scores equals the number of senses and the maximum is at least **1.5×** the runner-up (and above 0), it attaches to that sense; otherwise it goes to the line's first section with `sense_id` NULL. Groups are per section by (sense, `sense` text); unattached groups first (generic equivalents), then in sense order. `indicator` is the `sense` text; a lowercase prefix of at most 3 words before ": " ("agriculture: to sort through") moves to the first row's labels. Gender: masculine → m, feminine → f, both → m/f, neuter → n, plural appends " pl" ("m pl"). Other tags become labels; rows without a `word` are skipped; duplicate words in a group are dropped.
  - **Collocates (experimental, `--no-collocates` disables):** only for senses of verb-like sections (`verb`, `transitive_verb`, `intransitive_verb`) whose gloss starts with "To " (case-insensitive). The collocate is the **first parenthetical directly after the verb phrase** (at most 6 words before the "("; later parentheticals are ignored): "To bear or give birth to (a child)" → "a child", "To emit (fumes, gases, etc.)" → "fumes, gases, etc.", "to report on (criminals etc)" → "criminals etc". It is rejected when it contains a digit, `:` or `;`, has more than 6 words, starts with "followed", "more", "usually", "especially", "of", "in" or "as" (or any `COLLOCATE_LABEL_WORDS` entry), is capitalised or a lone adverb (a label), or is a single function word ("to", "in", ...) or "something"/"someone"/"somebody" etc. Stored as a one-item JSON array on every row of the group; NULL (never `"[]"`) when there is none or no sense is attached.
  - **Reverse glosses (`origin='reverse_gloss'`)**, after the table groups of each line: look up the lowercase headword in the French index. A French verb maps to the line's first verb-like section, a noun to its `noun` section, anything else to the same pos. If that French word is already a translation row of the section (table or earlier reverse), no row is added and the French sense's examples attach to that row; otherwise a new group follows the table groups (word, gender, indicator = the other gloss items joined by ", ", the French sense's labels, `origin_sense_id`). Examples are swapped for EN→FR: `text` is the English translation, `translation` the French sentence, `text_lang` en, `matched='translation'`.
  - **Synonyms:** sense-level synonyms go with their sense; top-level `synonyms[]` (first 30) go to the line's first section.
- **Limitations (heuristics, exposed through `origin`/`matched`/`collocates`):**
  - `_dis1` is undocumented. Even on "run" the winner for "courir" (15 vs 14) is not clear, so it lands in the first section instead of the "go at a fast pace" sense. English translations are sparse (12 French rows for 112 senses of "run").
  - The collocate heuristic is a text pattern on English glosses; it is conservative after the tightening, but still unverified against real data beyond samples.
  - Reverse glosses match exactly (lowercase, "to/a/an/the" stripped): "run, running" gives "run" and "running" but no inflections or paraphrases, and a French word is only added to the first verb-like section. A French sense that glosses to a headword attaches to that headword whatever sense of the English word is meant.
  - Sense `topics` are stored as Kaikki gives them (long hierarchical lists).
  - A French example attaches only to its own sense's group, so "courir" has examples only under "to go".
- **Tatoeba (pass 3, `--tatoeba-dir`).** Inputs are the **decompressed** `eng_sentences_detailed.tsv`, `fra_sentences_detailed.tsv` and `eng-fra_links.tsv` (run `bunzip2 -k` on the `.tsv.bz2` exports first; there is no bz2 crate). Treated as untrusted: bad UTF-8 and malformed lines are skipped. `--tatoeba-date` is stored as `pack_meta.tatoeba_export`; `license` and `attribution` gain the CC BY 2.0 FR notice with per-sentence authors.
  - **Memory-bounded streaming.** Read the links into a `Vec<(eng, fra)>` (about 445k), collect the needed ids into HashSets, stream both sentence files keeping only the needed (text, author) (the full files are never held), load the lexicons and targets from the pack being built, walk the pairs once into bounded per-key buffers (the best N, sort on insert, ids only), then insert everything at the end inside the build transaction. Pairs with a missing side or either text over 200 characters are skipped (counted).
  - **Tokenizer** (`tatoeba::tokenize`): `search_key` (lowercase, diacritics stripped), `’` becomes `'`, split on characters that are neither alphabetic nor `'` nor `-`, trim leading/trailing `'`/`-`. French also splits on apostrophes ("l'homme" → "l", "homme"; "j'ai" → "j", "ai"); English keeps them ("don't"). Lookup keys per token: the token, its hyphen parts ("peut-etre" also gives "peut", "etre"), and for English a possessive without "'s".
  - **Lexicon (per language, only its own language):** token → headword ids from `headwords.word_norm` plus `form_index`, **only for headwords with at least one translation row** (English: target 'fr'; French: target 'en'). This is the stopword guard: tokens with no translation rows never match anything, and "run", "ran" and "courir" still work. Function words that do have translation rows ("the" → "le", "être" → "to be") still match, bounded only by the caps (see limitations). A token that is the spelling of one headword and merely a form of another counts only for the first when deciding headword-only candidates ("cours" the noun, not courir); translation matching uses all headwords.
  - **Targets.** English headword: its French translation words (table and reverse_gloss rows, target 'fr'). French headword: its 'gloss' words (target 'en'). Parentheticals are dropped; English loses a leading "to "/"a "/"an "/"the "; French loses a reflexive "se "/"s'". A one-token word matches a sentence token equal to it, or a token that is the spelling or a form of the word's own headword id (the headword id of the first token when it exists in the pack). A multi-word item matches only by normalized substring on word boundaries over the sentence's tokens joined by spaces (no inflection: "bring up" does not match "brought up").
  - **EN→FR, for each pair:** for each English headword h among the English tokens: every target of h that the French side matches attaches the pair to that translation row (`matched='translation'`, `translation_id`, `section_id`); per pair and distinct translation word only the first row (section order, then row id) gets it. If no target matches, the pair is a **headword-only** candidate of h (`matched='headword'`, `section_id` of h's first section that has translations, `translation_id` and `sense_id` NULL). Row: `text` English, `translation` French, `text_lang='en'`, `source='tatoeba'`, `tatoeba_id`/`author` of the English sentence, `tatoeba_tr_id`/`tr_author` of the French one.
  - **FR→EN is symmetric:** French headwords among the French tokens, their 'gloss' targets against the English side; `text` French, `translation` English, `text_lang='fr'`.
  - **Document-frequency cutoff (`--tatoeba-max-df`, default 0.01).** After dropping unusable pairs, each headword's df is counted per language over the distinct linked sentences (tokenize, map to headword ids with forms, once per sentence; a token with no headword uses its own df). A translation word (EN→FR) or gloss word (FR→EN) whose headword df is above that fraction of the language's linked sentences is not match evidence; the pair then falls back to headword-only for the source headword. A multi-word item is excluded only when every one of its words is above the threshold. Stats print the absolute limit, the number of excluded words per language and the 15 with the highest df. On the trial pack this cut translation-matched pairs from 425k to 301k of 445k.
  - **Caps and preference.** 2 per translation row, 5 per headword-only key (per direction). Candidates are ordered by the length of the `text` side: 20-90 characters first, then shorter, then by ids (deterministic). `ord` of Tatoeba pairs on a translation starts at 10 so Wiktionary pairs come first. Per key, candidates with the same `text` (for example the tu and vous variants of one English sentence) count once: the preferred one is kept.
  - **Stats:** pairs read / unresolved / too long, pairs matched by translation (any direction) / headword-only / none, rows inserted by kind and by text language.
  - **Limitations.** Matching is lexical, not sense-aware: **polysemy** attaches a pair to the right translation word in the wrong sense ("point" → "indiquer" for "point me in the right direction", "about" → "de"). A French word can also match **in an unrelated sense or part of speech** ("cours" the noun for courir, "court" the adjective), because a form of the lemma is accepted. Very frequent translation words (de, le, être, avoir, "on", "point") are cut by a **document-frequency cutoff** (below), so they no longer count as evidence; moderately frequent words just under the cutoff can still match many pairs, and the caps then keep the shortest preferred ones, not the best. Translation words without a headword in the pack match by exact token only. Multi-word items are not inflected. Smarter matching is in ROADMAP.md "Ideas".
- **Slimming (default; `--full` skips it).** After all passes (Kaikki, form-of stubs, Tatoeba) and before ANALYZE/VACUUM, `Db::slim` deletes every headword with no `translations` row in any of its sections (any origin, any target), with its pos_sections, senses, examples (by section or sense), synonyms and form_index rows (set-based SQL over temp tables), then checks that no table references a removed row (the build fails otherwise). French headwords with glosses have 'gloss' rows, so they stay. `pack_meta.coverage` is `translated` (slim) or `full`. Stats print the headwords, sections and senses removed. Words that are dropped fall back to the REST definition in core (`--def` and the overview), so only offline monolingual definitions are lost.
- **Output:** `qamus-en-fr.sqlite` (fixed name; the Kaikki date lives in `pack_meta.version` and the manifest) → `VACUUM` → `zstd -19 --long=27` → `.sqlite.zst` + `.sha256` + `manifest.json` + `NOTICE.txt` + `LICENSE-DATA.txt` (see "Building a data pack").
- **Build inputs** are about 600 MB of downloads (English .gz, French .gz, Tatoeba). The maintainer or CI runs the build, never users.
- **Dependencies** `flate2` and `zstd` belong to the pack crate only.

## Pack distribution and install (`crates/core/src/install.rs`)

- Release asset: zstd-compressed `.sqlite.zst`, plus `.sha256` and a `manifest.json`, with the pack's own LICENSE/NOTICE. GitHub Releases allow up to 2 GiB per file with no bandwidth limit.
- **Manifest URL** (fixed `packs` release tag, the build workflow of step 6 must keep updating it): `https://github.com/korex-f/qamus/releases/download/packs/manifest.json`. Shape: `{"packs":[{"name":"en-fr","version":"…","url":"…","sha256":"…","size":N,"uncompressed_size":N,"license":"…"}]}`. `size` is the compressed size, `sha256` is of the `.zst`.
- `qamus data install <name> [--from <path|url>]`: `install(name, InstallSource::{Manifest|Path|Url}, progress)`:
  1. stream the download (or local file) through a `sha2` hasher into `<name>.sqlite.zst.part` in `packs_dir()`;
  2. verify the sha256 when known (manifest, or a `.sha256` sibling of a `--from` path/URL; unknown means unchecked); a mismatch deletes everything and errors (`Error::Checksum`);
  3. stream-decompress with `ruzstd` (pure Rust, so the CLI has no C zstd) into `<name>.sqlite.tmp` (aborts if it exceeds the manifest's `uncompressed_size`);
  4. `Pack::open` validates the schema (a bad pack deletes the temp file);
  5. atomic rename to `<name>.sqlite`.
  Progress goes through `FnMut(Progress{phase, done, total})`; the CLI prints it on stderr. Names are restricted to `[A-Za-z0-9_-]`.
- `qamus data list [--json]` (name, version, size, path), `qamus data remove <name>`.
- Without a pack, `qamus run` shows the REST definition and a notice explaining `qamus data install en-fr`; `--fr` etc. fail with "no offline data installed".
- **Measured size** (2026-12-08: Kaikki 2026.10.30, Tatoeba 2026-12-05). **Slim (default): 231 MiB installed, 58.7 MiB as `.zst`** (`zstd -19 --long=27`); 187,874 headwords kept, 661,068 dropped (no translations). Build 126 s (slimming about 10 s), peak RSS 688 MB; install 2.4 s. **Full (`--full`): 516 MiB, 139 MiB `.zst`**, 849k headwords; senses (146 MB) and pos_sections (113 MB) dominate it. The pre-build estimate was 65–75 MB.

## Building a data pack

- **Locally:** `scripts/build-pack.sh [WORK_DIR]` (or `$WORK`, default `./build`, git-ignored). It downloads the Kaikki English/French `.jsonl.gz` and the Tatoeba `eng`/`fra` `*_sentences_detailed.tsv.bz2` plus `eng/eng-fra_links.tsv.bz2` (resumable curl, User-Agent `qamus-pack-build`), checks them (`gzip -t`, `bunzip2 -kf`), derives the version (Kaikki: `Last-Modified` of the English dump as `YYYY.MM.DD`, override `$KAIKKI_VERSION`; Tatoeba: `Last-Modified` of the links file as `YYYY-MM-DD`, override `$TATOEBA_DATE`), runs `qamus-pack build`, then writes `qamus-en-fr.sqlite.zst` (`zstd -19 --long=27 -T0`), `.sha256`, `manifest.json`, `NOTICE.txt` and `LICENSE-DATA.txt` and prints a size summary. Needs curl, bzip2, zstd and cargo. About 600 MB of downloads and a long, CPU-heavy build.
- `--long=27` is safe: `ruzstd` only rejects windows above the format maximum, so the installer decodes it (it allocates a 128 MiB window while decompressing).
- **CI:** `.github/workflows/build-pack.yml`, `workflow_dispatch` only (optional inputs `kaikki_version`, `tatoeba_date`), ubuntu-latest, 90 minute timeout. It runs the script, uploads the assets as the workflow artifact `pack-en-fr`, and publishes them to the release tagged `packs` (created as "Data packs" if missing, `gh release upload packs ... --clobber`) with the default `GITHUB_TOKEN` (`contents: write`).
- **Release `packs`:** fixed tag, holds `qamus-en-fr.sqlite.zst`, `qamus-en-fr.sqlite.zst.sha256`, `manifest.json`, `NOTICE.txt`, `LICENSE-DATA.txt`. Each build replaces them in place, so `MANIFEST_URL` in `install.rs` stays valid.
- **Manifest** (exactly what `install.rs` deserializes; `license` is informational): `{"packs":[{"name":"en-fr","version":"<kaikki date>","url":"https://github.com/korex-f/qamus/releases/download/packs/qamus-en-fr.sqlite.zst","sha256":"<of the .zst>","size":<zst bytes>,"uncompressed_size":<sqlite bytes>,"license":"…"}]}`.

## JSON contract v2

`--json` output is what Walker, Hyprland scripts and the GTK app consume. **Schema 2 replaced schema 1.** The serde derives in `core/src/entry.rs` are the contract; `JSON_SCHEMA_VERSION = 2` is the single version constant (the REST `LookupResult` is internal and never printed). Optional fields and empty lists are omitted. The CLI prints pretty JSON.

- Common: `schema` (2), `query`, and `found: true` (added by the CLI). Not found: `{"schema":2,"found":false,"query":…}` with exit 1, plus optional `did_you_mean:[{word, lang}]` (close spellings from `Dictionary::fuzzy`, at most 5, omitted when empty; additive). Text mode prints `Did you mean: a, b?` on stderr after the not-found line (words once each); when the REST fallback fails with a source error, the line is still printed before the error (text only). Errors: `{"schema":2,"found":false,"error":{"kind","message"}}` on stdout with exit 2 (`kind`: `offline|rate_limited|http|parse|no_pack|pack|install|cache|other`).
- `BilingualEntry` (`--to <code>`): `schema, query, headword, source_lang, target_lang, match` (`exact|lowercased|diacritics_stripped|inflection`), `pronunciations[{ipa, accents[]}]`, `sections[]`, `more_examples[]`, `pack{name, version, attribution}`.
  - section: `pos, pos_label, forms[{form, tags[]}], senses[]`.
  - sense (one translation group): `indicator, labels[], domains[], collocates[], translations[{word, gender m|f|pl|m/f, labels[], note}], examples[], origin` (`table|reverse_gloss|gloss`).
  - example: `text, translation, source` (`wiktionary|tatoeba`), `matched` (`sense|translation|headword`), `author, tatoeba_id, translation_author, tatoeba_translation_id`.
- `DefinitionEntry` (`--def`): `schema, query, headword, lang, match, pronunciations, sections[{pos, pos_label, forms, senses[{gloss, labels, domains, qualifier, examples, subsenses[]}], synonyms[]}], source` (`pack|wiktionary`)`, pack{…}` (pack only), `provenance{source, cached, stale, fetched_at}` (REST only).
- `Overview` (default): `schema, query, cards[], more[]` (hints such as `--fr`, `--def`), `notice` (for example no offline data installed). Cards are tagged with `kind`:
  - `definition{lang, headword, pronunciations, senses[{pos_label, gloss, labels}]}`
  - `synonyms{lang, words[]}`
  - `translation{source_lang, target_lang, senses[{pos_label, indicator, translations[]}]}`

  Per source language when a word exists in both.
- `qamus suggest --json`: `{"schema":2,"query","suggestions":[{word, lang, matched: exact|inflection|prefix|fuzzy}]}` (always exit 0 unless an error; no `found` key). Additive document type.
- `qamus data list --json`: `{"schema":2,"packs":[{name, version, size, path}]}`.
- `origin` and `matched` are always exposed so consumers can mark heuristic data.
- `labels` are display-normalised (see Reader assembly rules: junk, grammar and qualifier tags dropped, hyphens shown as spaces) and `pronunciations` are reduced to one transcription per accent. This changes content, not shape, so there is no schema bump.

**Adding an optional field is fine. Renaming, removing or retyping a field requires bumping the schema version** and noting it in the README. (Schema 1, `languages[...]`/`groups[...]`, is gone.)

## CLI (`crates/cli`: `main.rs` args and commands, `render.rs` layout, `out.rs` colour and pager)

- `qamus <word>`: overview (Definition card with the first 2 senses, Synonyms, translation card per target with the first 2 groups, `More: --fr  --def`, the notice if any). One block per source language when the word exists in several (`course`).
- `qamus <word> --fr|--en|--<code>` (= `--to <code>`): full OH-style entry into that language. `--def`: full monolingual definition (pack, else REST). `-l/--lang <code>`: restrict the source language. `--json`, `--refresh` (REST only), `--offline` (packs only, also `QAMUS_OFFLINE`), `--no-pager`, `--color auto|always|never`, `--style auto|full|plain`, `--about`, `data install|list|remove`, `cache stats|clear`. `qamus suggest <prefix> [--limit N] [-l code] [--json]` prints `word<TAB>lang` lines (JSON: see contract; never paged or framed); `suggest` is a real subcommand so `normalize_args` leaves it alone. `qamus lookup <word>` still works as the hidden subcommand the shorthand expands to.
  - **`--stdin`** (on `lookup`, so also the shorthand `qamus --stdin ...`, and on `suggest`) reads the query from standard input so front-ends never put user text (for example clipboard contents) in argv. `read_query` in `main.rs`: at most 4096 bytes (more is `input too long`, exit 2, JSON error kind `other`), valid UTF-8 or an error, the text up to the first CR/LF, trimmed. Empty: `suggest` gives no suggestions (exit 0), `lookup` is an error (exit 2). A positional word together with `--stdin` is a clap usage error (exit 2). No JSON change.
- `normalize_args` (pre-pass, unit-tested): rewrites `--<code>` to `--to <code>` only when `<code>` is a language of an installed pack (`qamus_core::known_langs`, which falls back to the built-in table when no pack is installed, so `--fr` parses and then reports "no offline data"); `--def`/`--to` are reserved; unknown codes are left for clap to reject; nothing after `--` is touched. It then inserts `lookup` before the first argument that is not a global flag, subcommand, `-h/-V` or `--about`.
- Rendering (`render.rs`, strings with ANSI styles): bold headword, `| BrE x, AmE y |` (one IPA carrying both accents is shown once, slashes stripped), POS letters `A  noun`, past/pp verb forms on the POS line labelled in the *target* language (fr: `prét`, `pp`; default `past`, `pp`), numbered senses with a dim `(indicator)`, bold translations with dim italic gender, `, `-separated, the group ending with `;`, italic `[collocates]`, register labels (yellow, at most 3) and domains (magenta, title-cased, at most 2), `▸` examples (at most 3 per sense) with the translation dim on the next line and a dim `(Tatoeba)` marker, `(from French entry)` on `reverse_gloss` senses, a "More examples" block, and a dim footer (short form of the pack attribution, or the REST provenance) ending with `qamus --about`.
- Colour is decided before paging (`out::use_color`): `--color always|never`, else stdout is a TTY, `NO_COLOR` is unset and `TERM` is not `dumb`. The renderer always emits ANSI and `out::finish` strips it when colour is off.
- **Pager:** `out::should_page(is_tty, no_pager, json)`. On a TTY (no `--no-pager`, no `--json`) the text is piped to `$PAGER` (split on whitespace), default `less -FRX` (`-F` exits when the text fits one screen; `LESS=FRX` is set for `less` when `LESS` is unset). A pager that cannot be spawned means direct output; a broken pipe is ignored. Piped output is never paged.
- **Layouts (`--style full|plain|auto`, default `auto`, env `QAMUS_STYLE`; the flag wins, an unknown env value is ignored).** `plain` is the layout described above, unwrapped, for pipes and scripts. `full` is the bat-style frame (`render/frame.rs`, wrapping in `wrap.rs`). `auto` is full when stdout is a TTY, plain when piped; `--json` is never framed. Colour stays under `--color`/`NO_COLOR`: a frame with colour off still draws the box.
- **Frame (`render/frame.rs`).** Same content and order as plain, drawn as a box-drawing grid like `bat --style=full`: a `─┬─` top rule, a header row, `─┼─` rules between header, POS sections, overview cards and "More examples", a `─┴─` closing rule, and the dim footer below it (wrapped, unchanged text). The gutter is 7 columns (dim, label centred) then a dim `│` and a space; the content column is `width - 9`.
  - Gutter: the POS letter (blue) on the POS line, the sense number on a sense's first line, the card label `def`/`syn`/`→fr` in the overview; empty otherwise. A blank gutter row follows each POS line.
  - Header row: bold headword and IPA (BrE/AmE labels when they differ, no `|` bars), the direction (cyan, `English → French`, or `Definition · English` for `--def`) flush right, or on the next line when it does not fit; the "“ran” is an inflected form of run" note is a dim second line.
  - Senses: no trailing `;`. Examples sit at 2 columns (`▸ `), their text and translation wrap at 4. `Tatoeba` and `from French entry` are dim tags flush right on the first line that has room (first, else last), otherwise on a line of their own, still flush right. Sub-senses (`a`, `b`, ...) of `--def` are indented in the content column.
  - Overview: one frame per source language, header = headword + IPA with the language on the right; Definition, Synonyms and translation cards separated by `─┼─`; the yellow notice and the dim `More:` line go inside the frame before the closing rule.
  - Only the 16 ANSI colours are used (no truecolor), so terminal themes apply.
- **Width and wrapping.** `out::terminal_width()` is decided before paging, from the real terminal (`terminal_size`, stdout) when stdout is a TTY, else `$COLUMNS`, else 80, clamped to 40..120 (`out::resolve_width`, pure). Text wraps to the content width with hanging indents (sense continuation under its text, examples under the text after `▸ `); `wrap::wrap` breaks only at spaces (a word wider than the line is split) and measures with `unicode-width` (combining marks 0, wide characters 2). Both `unicode-width` and `terminal_size` are tiny and add no unsafe to our code.
- `qamus --about`: version, code licence, each installed pack's version, licence and attribution (from `pack_meta`), the Kaikki citation, the Tatoeba note and the data paths.

## TUI (`crates/cli/src/tui/`, feature `tui`)

`qamus tui`, and bare `qamus` when **both stdin and stdout are terminals** (`bare_action`, unit-tested; otherwise bare `qamus` prints the help and exits 2 as before). `--no-history` disables history. The `tui` cargo feature is on by default; `--no-default-features` builds a CLI without ratatui (the subcommand is then absent). Dependency: `ratatui` 0.29 with `default-features = false, features = ["crossterm"]` (0.30 needs rustc 1.88, above the 1.85 MSRV; crossterm is used through `ratatui::crossterm`, no direct dep). Release size: 8.60 MB without it, 8.95 MB with it (+4%).

- **Offline only.** `Dictionary::new(Cache::open_in_memory(), [])` with the installed packs and `.offline(true)`: no network and no touching of the REST cache. With no pack installed the screen is a centered notice about `qamus data install en-fr` (Esc/Ctrl+C quit).
- **Layers.** `app.rs` is the pure state machine: `App::handle_key(KeyEvent, Time) -> Action` and `App::tick(Time)`; time (`Time{at: Instant, unix_ms}`) is passed in, so tests inject a clock and need no terminal. `view.rs` draws an `&mut App` into a ratatui `Frame` (it stores the pane height, page size and max scroll back in the app). `mod.rs` owns the terminal (`ratatui::init/restore`, panic hook included), the event loop (poll until the next deadline, batch pending events into one redraw) and history saving. Lookups use only core (`suggest`, `overview`, `bilingual`, `definition`); no lookup logic is in the TUI.
- **Behaviour.** The list shows `Dictionary::suggest` (limit 30; fuzzy items dim, title "Did you mean" when all are fuzzy) or, with an empty query, the Recent history. The selected item loads in the current view (Overview, bilingual into the first pack language that differs from the item's language, or Definition), restricted to the item's language; moving the selection or typing loads it after an 80 ms debounce, a view change or Enter loads at once. The pane title is the mode ("English → French"). A word with no entry in a view shows "Not found" with the reason. Minimum size is 50x12, else a "Terminal too small" notice. `?` opens help only when the query is empty or the entry is focused (otherwise it is a character); F1 always.
- **Keys.** See the README table. Ctrl+Delete removes a Recent word (Ctrl+X as a fallback for terminals that do not report it). Mouse is not captured.
- **Renderer model (shared with the CLI).** The framed layout builds a `render::Doc` (`frame.rs`): `Row::{Rule, Text{gutter, line}, Gap, Footer}` with `Line = Vec<Piece{text, anstyle::Style}>`, already wrapped for a width and gutter. `Doc::to_ansi` draws the bat-style frame (CLI output is byte-identical to before the split); the TUI's `view::doc_lines` turns the same rows into ratatui lines: the gutter (POS letters, sense numbers, `def`/`syn`/`→fr` labels) stays a 5-column left column, `┼` rules become dim horizontal lines, the top and bottom rules are dropped (the pane border replaces them), anstyle effects and the 16 ANSI colours map to ratatui modifiers and colours. No ANSI string is ever parsed back. With `NO_COLOR` (or `--color never`) only bold/dim/italic/underline are kept, and selection uses reverse video.
- **History** (`qamus_core::history`, shared with the future GTK app). `History` is a pure value (`record` dedupes by `(word, lang)`, moves to top, caps at 100; `remove`, `clear`, `parse`, `to_json`); `HistoryStore` reads and writes the file atomically (temp file plus rename). File: `$XDG_STATE_HOME/qamus/history.json` (default `~/.local/state/qamus/`, `paths::history_file`), `{"version":1,"entries":[{"word","lang","at"}]}`, `at` in unix ms, newest first. Read validation: file at most 64 KB, at most 100 entries, word at most 64 chars without control characters, lang `^[a-z]{2,3}$`; invalid entries are dropped. A file that is missing is empty history; one that exists but cannot be parsed (bad JSON, wrong version, too large, not UTF-8) is an error: the TUI shows it once in the footer, runs with recording off, and never writes the file. Recording rule: an entry shown for at least 1 s, or opened with Enter; not-found views are never recorded.
- **Tests.** `tui/tests.rs`: state machine (editing, selection, mode cycling, focus, scrolling, quit, help, history rules with an injected clock) and `TestBackend` renders over the core fixture pack, exposed with `qamus-core`'s `test-util` feature (`pack::testpack::pack()`, a dev-dependency of the CLI).

## Releases

`.github/workflows/release.yml` runs on a `v*` tag push (and on `workflow_dispatch`, which builds everything but skips publishing and keeps the files as workflow artifacts: the dry run before tagging).

- Jobs: `meta` (workspace version; on a tag it must equal the tag without `v`, else the run fails), `assets` (completions and man page from one native build, since they do not depend on the target), `build` (matrix, `-p qamus` only), `publish` (tag only, `contents: write`).
- Targets: `x86_64-unknown-linux-musl` (ubuntu-latest), `aarch64-unknown-linux-musl` (native `ubuntu-24.04-arm`), `aarch64-apple-darwin` and `x86_64-apple-darwin` (cross-compiled on macos-latest, Apple Silicon). The Linux jobs install `musl-tools` and set `CC_<target>=musl-gcc` and the linker so `aws-lc-sys` and bundled SQLite build against musl.
- Artifacts: `qamus-<version>-<target>.tar.gz` (binary, README, licences, `completions/`, `man/`), `qamus_<version>_<amd64|arm64>.deb` (cargo-deb), `qamus-<version>-1.<x86_64|aarch64>.rpm` (cargo-generate-rpm), `SHA256SUMS`. The deb/rpm file lists are `[package.metadata.deb]` and `[package.metadata.generate-rpm]` in `crates/cli/Cargo.toml`; they read the generated files from `target/assets/`.
- Publishing: `gh release create` with `--generate-notes --verify-tag`, or `gh release upload --clobber` when the release exists.
- macOS arm64 runners sometimes never start ("capacity constraints"); re-run the failed job with `gh run rerun <id> --failed`. Publishing waits for every build.
- **Nix** (`flake.nix`, input `nixpkgs` only): `packages.<system>.default` builds `-p qamus` with `rustPlatform.buildRustPackage` (version read from the workspace `Cargo.toml`, tests of `qamus` and `qamus-core`, completions and man page installed from the binary), plus a `devShell` and `nixfmt-rfc-style` as `formatter`, for the four linux/darwin x86_64/aarch64 systems. `.github/workflows/nix.yml` runs `nix flake check`, `nix build` and a few smoke checks on ubuntu-latest, ubuntu-24.04-arm and macos-latest for changes to the flake or the Rust sources. Update with `nix flake update`. `flake.lock` is generated by CI the first time (uploaded as the `flake.lock` workflow artifact); commit it from there.
- **Homebrew tap** (`korex-f/homebrew-tap`, `Formula/qamus.rb`): installs the release tarballs (completions, man page) per OS/arch; the version comes from the URLs (`brew audit --strict` rejects a redundant `version`). **It updates itself:** the tap's `update.yml` runs every 6 hours (and on demand: `gh workflow run update.yml -R korex-f/homebrew-tap`), finds the highest `vX.Y.Z` release of this repo (ignoring `packs`, drafts and prereleases), waits until its `SHA256SUMS` exists, rewrites the four URLs and sha256s (`.github/scripts/bump.py`), runs `brew audit --strict --online`, `brew install` and `brew test` on Linux, and pushes only if they pass, with the tap's own `GITHUB_TOKEN` (no secret in this repo). GitHub disables scheduled workflows after 60 days without commits in the tap; re-enable it in the tap's Actions tab, or run it by hand. The tap's `test.yml` checks the formula on ubuntu-latest and macos-latest on every push.

## Licensing

This section is an interpretation, **not legal advice**.

- **Code:** MIT OR Apache-2.0.
- **The pack is CC BY-SA 4.0** (Wiktionary share-alike; per the CC FAQ the original licence applies to adaptations). It cannot be MIT/Apache. It is therefore shipped as a **separate Release asset with its own LICENSE and NOTICE** (attribution to Wiktionary contributors, a link to the licence, the changes made) and **never embedded in the binary** (no `include_bytes!`). The reading that a separate asset keeps the code MIT/Apache is standard practice, but it is an interpretation. Whether a database counts as an adaptation or a collection varies by jurisdiction.
- **Tatoeba is CC BY 2.0 FR with per-author credit.** Keep `author` per sentence and the CC BY 2.0 FR notice in `pack_meta`. Do **not** relabel Tatoeba sentences as BY-SA. `--json` and `--about` expose attribution. Whether a generic "Tatoeba contributors" credit would suffice is UNVERIFIED, so per-sentence authors (about 4 MB) are kept. Whether a strict reading of the BY 2.0 FR text requires derivatives to stay under BY is also UNVERIFIED. If that matters, ship the Tatoeba rows as a separate table or asset with their own NOTICE.
- **Kaikki citation:** Tatu Ylonen, "Wiktextract: Wiktionary as Machine-Readable Structured Data", Proceedings of the 13th Conference on Language Resources and Evaluation (LREC 2022), pp. 1317–1325, with a link to https://kaikki.org. It goes in the README, `--about` and `pack_meta`. Kaikki states no separate licence of its own in the pages read (UNVERIFIED beyond that). The data derives from Wiktionary, so CC BY-SA applies.
- **Quotations are dropped** (`type: "quotation"`), because they may embed third-party text under other terms.

## Conventions

- Rust 2024 edition, MSRV 1.85, `unsafe_code = "forbid"`.
- CI runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- Errors: `thiserror` in core (`qamus_core::Error`, `SourceError`), `anyhow` only in binaries.
- Dependencies are lean on purpose. Justify any new crate in the PR or commit message. HTML stripping, XDG paths and migrations are hand-written for that reason.
- **The pack crate's dependencies (`flate2`, `zstd`, and so on) stay out of the CLI binary.** The CLI only reads packs, using `rusqlite`, `ruzstd` and `sha2`.
- **Never edit a shipped migration: add a new file and append it to `MIGRATIONS`.** `PRAGMA user_version` records the last migration applied.
- **Tests never touch the network.**
  - Parsers and importers are pure functions tested against fixtures. Importer fixtures are trimmed real Kaikki lines under `crates/pack/tests/fixtures/` (step 3): run, courir, maison, course and passer; see the README there for the one synthetic line.
  - Core assembly is tested on a tiny hand-built pack (`crates/core/src/pack/testpack.rs`, in-memory SQLite built from `PACK_SCHEMA_SQL`). REST code is tested with an in-memory cache and a mock `Source`, using `crates/core/tests/fixtures/`.
  - The single live test is `#[ignore]`d: `cargo test -p qamus-core --test live -- --ignored`.
- Commits: small, focused and conventional (`feat(core): …`, `fix(cli): …`, `docs: …`, `build(aur): …`). Opus plans and reviews; Sonnet workers implement each step in small reviewed commits.
- Run `cargo fmt --check`, `clippy -D warnings` and `cargo test --workspace` after every step.

### Refreshing REST fixtures

```sh
UA='qamus-fixtures (https://github.com/korex-f/qamus)'
cd crates/core/tests/fixtures
curl -sA "$UA" https://en.wiktionary.org/api/rest_v1/page/definition/maison -o rest_maison.json
```
