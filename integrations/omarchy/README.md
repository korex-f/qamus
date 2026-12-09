# qamus for Omarchy

A dictionary overlay for the [Omarchy](https://omarchy.org/) shell (4.6), built on [qamus](https://github.com/korex-f/qamus), the English/French dictionary CLI.

Press a key, type a word, and see:

- suggestions as you type (English and French, tagged `EN`/`FR`),
- a compact preview of the selected word: IPA, translations with gender, the first definitions and synonyms.

The overlay has no dictionary logic of its own. It runs `qamus suggest` and `qamus <word> --offline --json`, and shows the answer as plain text.

## Keys

| Key | Action |
|---|---|
| typing | search (debounced, stale answers are dropped) |
| `Down` / `Tab`, `Up` / `Shift+Tab` (also `Ctrl+N` / `Ctrl+P`) | move the selection |
| `Enter` | open the full entry in a floating terminal (`qamus <word> -l <lang> --to <other>`) and close |
| `Ctrl+C` or `Ctrl+Y` | copy the first translation with `wl-copy`, then close |
| `Esc`, click outside | close |

A query that starts with `-` is not looked up (qamus would read it as an option).

## Copy lookup (a card under the pointer)

Copy a word with `Ctrl+C` in any app (double-click it first) and a small card appears just below the mouse pointer, with the headword, IPA, the first group of translations (gender in italics) and, when it adds something, one short definition. It is looked up offline and never touches the network.

- The card does not take keyboard focus, so your app keeps it. It disappears after about 6 seconds, when the pointer moves more than about 150 px away, on the next copy, or on click. Clicking it opens the full overlay with the word filled in.
- Wayland apps do not tell the shell where a word is, so the card goes at the pointer (`hyprctl cursorpos`), centred under it, kept on the monitor it is on and flipped above the pointer near the bottom edge.
- On by default. To turn it off, set `"copyLookup": false` in this plugin's entry of `~/.config/omarchy/shell.json` (the `plugins` array), or toggle it from a keybind, which also shows a short "Copy lookup on/off" notification:

  ```lua
  o.bind("SUPER + CTRL + SHIFT + C", "Copy lookup on/off (qamus)", [[omarchy-shell shell summon io.github.korex-f.qamus '{"popup":"toggle"}']])
  ```

  `"on"` and `"off"` work in place of `"toggle"`. Use `summon`, not `toggle`: `toggle` would close the overlay when it is open. While the setting is off, no clipboard watcher runs at all.

Privacy: the clipboard can hold passwords, so the plugin is strict.

- One `wl-paste --type text --watch` process (the way the built-in clipboard history watches) prints a marker per change. Nothing is read until the debounce (250 ms) passes, and then only if the offered types do not include `x-kde-passwordManagerHint` (password managers set it).
- The text is read once, cut at 256 bytes, and ignored unless, after trimming whitespace and surrounding punctuation, it is at most 48 characters and 3 words, made of letters of any script, spaces, apostrophes (`'` or `’`) and hyphens only, does not start with `-`, and is not camelCase. Digits, newlines, URLs, paths, identifiers such as `foo_bar` and `fooBar()`, and anything with symbols are skipped, silently.
- A copy identical to the previous one within 2 seconds is ignored.
- Only then `qamus suggest <text> --limit 1 --json` runs, and the card shows only when the top suggestion is `exact` or an `inflection` (a real word, not a prefix), followed by `qamus <word> -l <lang> --offline --json`.
- All commands are argument vectors; the clipboard text is never part of a shell string. Clipboard text is never logged or written to disk.
- It costs one idle `wl-paste` process, no timers while idle, and a 250 ms pointer poll only while a card is visible.

The plugin is `keepLoaded` so the watcher runs for the whole session. After updating the plugin to a version that adds files, restart the shell (log out and in) once: the running shell can keep using the old files until then.

## Requirements

- qamus 0.1.4 or newer (it has `qamus suggest` and `--offline`), on the shell's `PATH`.
- The offline pack: `qamus data install en-fr`.
- `wl-clipboard` (`wl-copy`, and `wl-paste` for the selection key).
- `jq` for the selection key.

## Install

```bash
omarchy plugin add https://github.com/korex-f/qamus --enable
```

The plugin lives in the qamus repository itself: `omarchy plugin add` clones the whole repo (about 1 MB of source the shell ignores) into `~/.config/omarchy/plugins/io.github.korex-f.qamus/`, with the plugin manifest at the repo root and the plugin under `integrations/omarchy/`. `omarchy plugin update io.github.korex-f.qamus` pulls the latest version.

Or by hand:

```bash
git clone https://github.com/korex-f/qamus ~/.config/omarchy/plugins/io.github.korex-f.qamus
omarchy plugin enable io.github.korex-f.qamus
```

Open it once to try: `omarchy-shell shell toggle io.github.korex-f.qamus`.

## Keybindings

Add this block at the end of `~/.config/hypr/bindings.lua`:

```lua
-- qamus: begin
do
  local qamus = os.getenv("HOME") .. "/.config/omarchy/plugins/io.github.korex-f.qamus/integrations/omarchy/hypr/qamus.lua"
  local file = io.open(qamus, "r")
  if file then
    file:close()
    pcall(dofile, qamus)
  end
end
-- qamus: end
```

| Keys | Action |
|---|---|
| `SUPER` + `CTRL` + `Q` | toggle the dictionary |
| `SUPER` + `SHIFT` + `CTRL` + `Q` | open it with the highlighted text (primary selection) as the query |

Both were free on a default Omarchy 4.6 install; check yours with `omarchy menu keybindings --print`. To use other keys, copy the two `o.bind` lines from `hypr/qamus.lua` into `bindings.lua` and change them. The selection key runs `bin/qamus-lookup-selection`, which reads the selection, cuts it to 200 bytes and passes it to the shell as JSON (`{"query": "..."}`).

## Menu entry

To list it in the Omarchy menu (under Trigger, next to Emoji), add this to `~/.config/omarchy/extensions/omarchy-menu.jsonc`:

```jsonc
{
  "trigger.dictionary": {"icon":"","label":"Dictionary","aliases":["dictionary","qamus","translate"],"action":"omarchy-shell shell toggle io.github.korex-f.qamus"}
}
```

## Languages

Strings are in `i18n/` (`en.json`, `fr.json`) and follow the Omarchy language setting. Add a file per language code to translate it.

## Development

```bash
bin/test
```

runs the logic tests (`tests/tst_logic.qml`, with `qmltestrunner`, offscreen), checks that every UI string exists in both catalogs and that every `Text` is `Text.PlainText`, and runs `omarchy plugin validate`. The parsing, bounding and request-guard logic lives in `src/Logic.js`.

For development, test a local build by linking it as `~/.local/bin/qamus` (the shell's `PATH` has `~/.local/bin` before `/usr/bin`): `ln -s "$PWD/target/release/qamus" ~/.local/bin/qamus`, and remove the link afterwards. The `QAMUS_BIN` environment variable of the shell process also overrides the binary. The published plugin uses `qamus` from `PATH`.

All text from qamus is treated as untrusted: outputs over 256 KB are ignored, lists and strings are capped, control characters are removed, and everything is shown as plain text. Commands are argument vectors; the one command that goes through a shell (the terminal launcher) has each part quoted.

## Licence

MIT OR Apache-2.0.
