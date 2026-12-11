# qamus

**qamus** (قاموس, "dictionary") is an English↔French contextual bilingual dictionary for the terminal (Linux, and macOS from the release binaries). It prints Oxford-Hachette-style entries (numbered senses, sense indicators, gender, examples with translations), gives a quick overview of a word at a glance, and works offline with a downloadable data pack. When no pack is installed, definitions still work online through Wiktionary.

## Example

```
$ qamus run
Definition — English
run  | ɹʌn |
  intransitive verb  To move swiftly.
  intransitive verb  To flow.
Synonyms: gallop, execute, start, tread, ladder
English → French
  intransitive verb  (to move quickly on two feet)  courir
  intransitive verb  (to flow)  s'écouler, couler
More: --fr  --def

$ qamus run --fr
run  | ɹʌn |
A  intransitive verb  prét ran  pp run
   1  (to move quickly on two feet)  courir;
      ▸ Tony runs every day. (Tatoeba)
        Antoine court tous les jours.
   2  (to flow)  s'écouler, couler;
      ▸ Your nose is running. (Tatoeba)
        Ton nez coule.
   3  (of a machine, to be operating normally)  marcher;
      ▸ The clock does not run. (Tatoeba)
        L'horloge ne marche pas.
   …
B  noun
  1  (quick pace)  course f;
     ▸ I have errands to run. (Tatoeba)
       J'ai des courses à faire.
```

And the other direction, an excerpt of `qamus maison --en`:

```
maison  | mɛ.zɔ̃, me.zɔ̃ |
A  feminine noun
  1  house;
     ▸ La maison est belle. (Tatoeba)
       The house is beautiful.
B  adjective
  1  homemade  invariable;
```

## Install

- **Homebrew** (macOS and Linux):
  ```sh
  brew install korex-f/tap/qamus
  ```
- **Nix** (flake; Linux and macOS, x86_64 and aarch64):
  ```sh
  nix run github:korex-f/qamus -- <word>
  nix profile install github:korex-f/qamus
  ```
  Then install the offline data once with `qamus data install en-fr`.
- **Prebuilt binaries** (Linux x86_64 and aarch64, static musl; macOS arm64 and x86_64): download from the [latest release](https://github.com/korex-f/qamus/releases/latest). Each `qamus-<version>-<target>.tar.gz` holds the binary, shell completions, the man page, the README and the licences; `SHA256SUMS` lists every file.
  ```sh
  tar xzf qamus-<version>-x86_64-unknown-linux-musl.tar.gz
  install -Dm755 qamus-<version>-*/qamus ~/.local/bin/qamus
  ```
  Packages for Debian/Ubuntu and Fedora/RHEL (they install the completions and man page too):
  ```sh
  sudo apt install ./qamus_<version>_amd64.deb         # or _arm64.deb
  sudo dnf install ./qamus-<version>-1.x86_64.rpm      # or .aarch64.rpm
  ```
- **Arch Linux:** the `qamus` PKGBUILD builds the tagged release from source. It is not on the AUR yet; until it is, build it from this repo:
  ```sh
  git clone https://github.com/korex-f/qamus && cd qamus/packaging/aur/qamus
  makepkg -si
  ```
  A `qamus-bin` package is planned.
- **From source** (Rust 1.85 or newer):

  ```sh
  cargo install --path crates/cli      # or: cargo build --release
  ```

Shell completions and the man page (the Arch, deb and rpm packages and the release tarballs already include them):

```sh
qamus completions zsh  > ~/.local/share/zsh/site-functions/_qamus     # zsh
qamus completions bash > ~/.local/share/bash-completion/completions/qamus
qamus completions fish > ~/.config/fish/completions/qamus.fish        # also elvish, powershell
qamus manpage > ~/.local/share/man/man1/qamus.1
```

Then install the offline data:

```sh
qamus data install en-fr
```

This downloads the pack from the GitHub release `packs` (about 59 MB download, 231 MB installed) and verifies its sha256. Use `--from <path|url>` to install from a local file or another URL. `qamus data list` shows installed packs and `qamus data remove en-fr` deletes one.

Where things live:

| What | Where |
|---|---|
| Data packs | `$XDG_DATA_HOME/qamus/packs/` (default `~/.local/share/qamus/packs/`) |
| Online cache | `$XDG_CACHE_HOME/qamus/cache.sqlite3` (default `~/.cache/qamus/`) |

macOS uses the same XDG-style locations (not `~/Library`).

Without a pack, `qamus <word>` still shows definitions fetched from Wiktionary (cached locally), with a notice about `qamus data install en-fr`. Translations need the pack.

## Usage

| Command | What it does |
|---|---|
| `qamus <word>` | Overview: definition, synonyms and translations at a glance |
| `qamus <word> --fr` / `--en` | Full bilingual entry into that language (same as `--to <code>`) |
| `qamus <word> --def` | Full monolingual definition (pack, else Wiktionary online) |
| `-l`, `--lang <code>` | Restrict the language of the headword |
| `--json` | Machine-readable output (see below) |
| `--no-pager` | Never use a pager |
| `--color auto\|always\|never` | Colour control |
| `--style auto\|full\|plain` | `full` draws a bat-style frame, `plain` is unframed text for scripts; `auto` frames on a terminal (env `QAMUS_STYLE`) |
| `--refresh` | Ignore the online cache and refetch (online definitions only) |
| `--say [--accent BrE\|AmE\|...]` | Play the word's pronunciation (a Wikimedia Commons recording, downloaded on demand and cached in `$XDG_CACHE_HOME/qamus/audio/`; needs `pw-play`, `paplay`, `mpv`, `ffplay` or `afplay`). Prints the file and its Commons page (licence) on stderr; needs a data pack that includes audio |
| `--offline` | Never use the network: packs only, an unknown word is not found (also env `QAMUS_OFFLINE=1`) |
| `qamus --stdin`, `qamus suggest --stdin` | Read the word or prefix from standard input (first line, at most 4096 bytes) so it never appears in the process arguments; all other flags work as usual |
| `qamus tui` (or bare `qamus` on a terminal) | Full-screen dictionary: live suggestions, entries, recent words (offline packs only; `--no-history` turns the history off). Keys below |
| `qamus suggest <prefix>` | Prefix completions from the installed packs, `word<TAB>lang` per line (`--limit N`, `-l <code>`, `--json`) |
| `--about` | Version, licences, installed data, credits and paths |
| `qamus data install\|list\|remove` | Manage data packs (`list` takes `--json`) |
| `qamus cache stats\|clear` | Inspect or clear the online cache (`stats` takes `--json`) |

Inflected forms are found too (`qamus ran --fr` gives the entry for "run"), and accents are optional (`eleve` finds `élève`). A word that exists in both languages, such as `course`, shows one block per language.

On a terminal, long output goes through `$PAGER` (default `less -FRX`, which exits at once when the text fits one screen). Colour follows `NO_COLOR` and `--color`. Piped output is plain text and is never paged.

## Terminal UI

`qamus tui`, or `qamus` with no arguments when stdin and stdout are terminals (piped, bare `qamus` still prints the help), opens a keyboard-driven dictionary: a search line on top, suggestions on the left as you type (your recent words when the line is empty), and the entry on the right, drawn like the framed CLI output. It reads the installed data pack only, so typing never waits on the network; without a pack it tells you to run `qamus data install en-fr`. Colours are the terminal's 16 ANSI colours and `NO_COLOR` is respected. Words you look at for a second, or open with Enter, are remembered in `$XDG_STATE_HOME/qamus/history.json` (default `~/.local/state/qamus/`, at most 100 words; `--no-history` disables it). A history file qamus cannot parse is never overwritten.

| Key | Action |
|---|---|
| type, Backspace, Delete, Left, Right, Home, End | Edit the search line (Ctrl+U clears it, Ctrl+W deletes a word) |
| Up, Down, Ctrl+P, Ctrl+N | Move the selection (entry updates after a short pause) |
| Tab, Shift+Tab | Cycle the view: Overview, translation into the other language, Definition |
| Enter | Open the entry: focus it and remember the word |
| PageUp, PageDown | Scroll the entry; with the entry focused also j, k, Up, Down, g, G, Space |
| Esc | Entry back to the search; clear the search; quit when it is empty |
| Ctrl+S | Play the pronunciation (when the title shows ♪) |
| Ctrl+Delete (or Ctrl+X) | Forget the selected Recent word |
| ? or F1 | Help (`?` types a character while a query is open) |
| Ctrl+C, Ctrl+Q | Quit |

The TUI is the default-on cargo feature `tui` (ratatui); `cargo build --no-default-features` builds a CLI without it.

## Omarchy overlay

On Omarchy 4.6 there is an optional shell plugin, [qamus-shell](https://github.com/korex-f/qamus-shell): a keyboard-driven dictionary overlay with suggestions as you type, an offline preview, Enter for the full entry, a "look up the selected text" key, a list of recent words, and a small card under the mouse pointer when you copy a word in any app. It needs qamus 0.1.4 or newer:

```sh
omarchy plugin add https://github.com/korex-f/qamus-shell --enable
```

See its README for the keybindings, the privacy rules and how to remove it.

## JSON output

`--json` is a stable contract (schema 2) meant for scripts, launchers such as Walker, and other front-ends. Every result carries `schema` and `query`, and the CLI adds `found`:

```json
{
  "schema": 2,
  "found": true,
  "query": "maison",
  "headword": "maison",
  "source_lang": "fr",
  "target_lang": "en",
  "match": "exact",
  "sections": [
    { "pos": "noun", "pos_label": "feminine noun",
      "senses": [ { "translations": [ { "word": "house" } ], "origin": "gloss" } ] }
  ]
}
```

(abridged: real output also has `pronunciations`, `forms`, `examples`, `pack` and more). Exit codes: `0` found, `1` not found (`{"schema":2,"found":false,"query":…}`), `2` error (`{"schema":2,"found":false,"error":{"kind","message"}}` on stdout). Optional fields may be added at any time; renaming, removing or retyping a field bumps `schema`. The full contract is in [AGENTS.md](AGENTS.md#json-contract-v2).

A word that is not found prints `Did you mean: house, hour, ...?` after the not-found message (from the installed packs, also with `--offline`); with `--json` the not-found document gains `"did_you_mean":[{"word":"house","lang":"en"}]` when there are any (exit stays 1).

`qamus suggest` is meant for launchers that complete as you type: it reads the packs only, matches ignoring case and accents, and lists exact headwords first, then lemmas of an inflected form (`ran` gives `run`), then headwords starting with the prefix (shortest first). Its `--json` is `{"schema":2,"query":"hou","suggestions":[{"word":"house","lang":"en","matched":"prefix"}]}` (`matched`: `exact`, `inflection`, `prefix` or `fuzzy`). When none of the first three match, it offers close spellings (`huose` gives `house`, `fuzzy`; typo distance 1 for 3 to 4 letters, 2 from 5, nothing under 3). It exits 0 even with no suggestions and 2 with an error (for example no pack installed). With `--offline`, a word absent from the packs is exit 1, and with no pack installed it is an error (`no_pack`).

## How entries are built, and the limits

- Data comes from Wiktionary (via Kaikki/Wiktextract) for words and translations, and from Tatoeba for example sentences.
- Senses marked "(from French entry)" are derived from French glosses: a French word whose English gloss is your word is offered as a translation.
- Tatoeba examples are matched by words, not by sense, so some land under the wrong sense.
- Collocates shown in `[brackets]` are an experimental heuristic read from English glosses.
- Coverage is uneven: Wiktionary has far fewer translations than senses ("run" has 112 senses and only a dozen French translations).
- The pack keeps only words that have translations. Other words fall back to online Wiktionary definitions.

`origin` and `matched` in the JSON mark every derived item. Details are in [AGENTS.md](AGENTS.md).

## Building the data pack (maintainers)

```sh
scripts/build-pack.sh [WORK_DIR]
```

It downloads the Kaikki and Tatoeba dumps (about 600 MB), builds the pack with `qamus-pack` and writes the `.zst`, checksum, manifest and notices. It needs curl, bzip2, zstd and cargo, and takes about 10 minutes on a desktop (about 2.5 minutes to build, 3.5 to compress) plus the download. The manual GitHub workflow `.github/workflows/build-pack.yml` runs the same script and publishes the assets to the `packs` release.

## Licence and attribution

This is not legal advice.

- **Code:** MIT OR Apache-2.0 ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
- **Data pack:** a separate download under **CC BY-SA 4.0**. It derives from [Wiktionary](https://en.wiktionary.org) (thanks to its contributors), extracted with Wiktextract and published by [Kaikki](https://kaikki.org). The pack is never embedded in the binary.
- **Citation:** Tatu Ylonen, "Wiktextract: Wiktionary as Machine-Readable Structured Data", Proceedings of the 13th Conference on Language Resources and Evaluation (LREC 2022), pp. 1317–1325, https://kaikki.org.
- **Example sentences** come from [Tatoeba](https://tatoeba.org) under **CC BY 2.0 FR**. The author of each sentence is kept in the pack and shown in `--json` and `qamus --about`.
- **Online fallback:** definitions fetched from the Wiktionary REST API are CC BY-SA 4.0 too.

## Roadmap

See [ROADMAP.md](ROADMAP.md) for what is next, what is on hold (a GTK app) and future languages (Arabic first).
