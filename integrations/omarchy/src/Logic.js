.pragma library

// Pure logic of the qamus overlay: payloads, qamus JSON documents, view
// models, request guarding. No QML types here, so it runs under qmltestrunner
// without a shell. Everything that comes from qamus or from the payload is
// untrusted: it is bounded and stripped of control characters here, and the
// QML only ever shows it with Text.PlainText.

var MAX_OUTPUT = 262144   // characters of qamus output we are willing to parse
var MAX_QUERY = 100
var MAX_WORD = 80
var MAX_TEXT = 160
var MAX_SUGGESTIONS = 8
var MAX_TRANSLATION_SENSES = 3
var MAX_TRANSLATIONS = 6
var MAX_DEFINITIONS = 3
var MAX_SYNONYMS = 8
var MAX_MESSAGE = 240

var LANG_RE = /^[a-z]{2,3}(-[A-Za-z0-9]{1,8})?$/
var MATCHES = { exact: true, inflection: true, prefix: true }
var POPUP_COMMANDS = { toggle: true, on: true, off: true }
var GENDERS = { "m": true, "f": true, "pl": true, "m/f": true, "n": true, "m pl": true, "f pl": true, "m/f pl": true, "n pl": true }

// Single-line, printable, bounded text.
function clean(value, max) {
  if (value === null || value === undefined) return ""
  var s = String(value).replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]+/g, " ").replace(/\s+/g, " ").trim()
  var limit = max || MAX_TEXT
  if (s.length > limit) s = s.slice(0, limit - 1) + "…"
  return s
}

function parsePayload(raw) {
  var out = { query: "", popup: "" }
  if (typeof raw !== "string" || raw.length === 0 || raw.length > 4096) return out
  try {
    var data = JSON.parse(raw)
    if (data && typeof data === "object") {
      if (typeof data.query === "string") out.query = clean(data.query, MAX_QUERY)
      // {"popup": "toggle"|"on"|"off"} switches the copy lookup; it never opens the overlay.
      if (typeof data.popup === "string" && POPUP_COMMANDS.hasOwnProperty(data.popup)) out.popup = data.popup
    }
  } catch (e) {}
  return out
}

function normalizeQuery(value) {
  return clean(value, MAX_QUERY)
}

// A query starting with "-" would be read as an option by qamus.
function canLookup(query) {
  return query.length > 0 && query.charAt(0) !== "-"
}

function targetLang(lang) {
  return lang === "fr" ? "en" : "fr"
}

function parseJson(text) {
  if (typeof text !== "string" || text.length === 0) return null
  if (text.length > MAX_OUTPUT) return null
  try {
    var data = JSON.parse(text)
    return data && typeof data === "object" && !Array.isArray(data) ? data : null
  } catch (e) {
    return null
  }
}

function errorOf(doc) {
  if (doc && doc.error && typeof doc.error === "object") {
    return { kind: clean(doc.error.kind, 24) || "other", message: clean(doc.error.message, MAX_MESSAGE) }
  }
  return null
}

function unreadable() {
  return { kind: "unreadable", message: "" }
}

// qamus suggest <prefix> --json
// state: "ok" | "empty" | "error"
function parseSuggestions(text, exitCode) {
  var doc = parseJson(text)
  if (!doc) return { state: "error", suggestions: [], error: unreadable() }
  var err = errorOf(doc)
  if (err) return { state: "error", suggestions: [], error: err }
  if (exitCode !== 0 || !Array.isArray(doc.suggestions)) return { state: "error", suggestions: [], error: unreadable() }
  var out = []
  var seen = {}
  for (var i = 0; i < doc.suggestions.length && out.length < MAX_SUGGESTIONS; i++) {
    var s = doc.suggestions[i]
    if (!s || typeof s.word !== "string" || typeof s.lang !== "string") continue
    var word = clean(s.word, MAX_WORD)
    if (!canLookup(word) || !LANG_RE.test(s.lang)) continue
    var key = s.lang + "\u0000" + word
    if (seen[key]) continue
    seen[key] = true
    out.push({ word: word, lang: s.lang, matched: MATCHES[s.matched] ? s.matched : "prefix" })
  }
  return { state: out.length ? "ok" : "empty", suggestions: out, error: null }
}

function strings(list, max, maxLen) {
  var out = []
  if (!Array.isArray(list)) return out
  for (var i = 0; i < list.length && out.length < max; i++) {
    if (typeof list[i] !== "string") continue
    var s = clean(list[i], maxLen || MAX_WORD)
    if (s) out.push(s)
  }
  return out
}

function firstCard(cards, kind) {
  for (var i = 0; i < cards.length; i++)
    if (cards[i] && cards[i].kind === kind) return cards[i]
  return null
}

function pronunciation(list) {
  if (!Array.isArray(list)) return ""
  var parts = []
  for (var i = 0; i < list.length && parts.length < 2; i++) {
    var p = list[i]
    if (!p || typeof p.ipa !== "string") continue
    var ipa = clean(p.ipa, 48)
    if (!ipa) continue
    var accents = strings(p.accents, 3, 8)
    parts.push(accents.length ? accents.join("/") + " " + ipa : ipa)
  }
  return parts.join("   ")
}

// qamus <word> -l <lang> --offline --json  (the Overview document)
// state: "ok" | "notfound" | "error"
function parsePreview(text, exitCode) {
  var doc = parseJson(text)
  if (!doc) return { state: "error", view: null, error: unreadable() }
  var err = errorOf(doc)
  if (err) return { state: "error", view: null, error: err }
  if (doc.found === false) return { state: "notfound", view: null, error: null }
  if (exitCode !== 0 || !Array.isArray(doc.cards)) return { state: "error", view: null, error: unreadable() }
  return { state: "ok", view: buildView(doc), error: null }
}

// True when `gloss` equals (trimmed, case-insensitive) a shown translation
// word of the same part of speech (an empty pos matches any).
function repeatsTranslation(translations, pos, gloss) {
  var g = gloss.trim().toLowerCase()
  for (var i = 0; i < translations.length; i++) {
    var t = translations[i]
    if (pos && t.pos && t.pos !== pos) continue
    for (var k = 0; k < t.items.length; k++)
      if (t.items[k].word.trim().toLowerCase() === g) return true
  }
  return false
}

function buildView(doc) {
  var cards = doc.cards
  var view = { headword: "", lang: "", ipa: "", targetLang: "", translations: [], definitions: [], synonyms: [], notice: clean(doc.notice, MAX_MESSAGE) }

  var def = firstCard(cards, "definition")
  if (def) {
    view.headword = clean(def.headword, MAX_WORD)
    view.lang = LANG_RE.test(def.lang) ? def.lang : ""
    view.ipa = pronunciation(def.pronunciations)
  }

  var tr = firstCard(cards, "translation")
  if (tr) {
    view.targetLang = LANG_RE.test(tr.target_lang) ? tr.target_lang : ""
    if (!view.lang && LANG_RE.test(tr.source_lang)) view.lang = tr.source_lang
    var groups = Array.isArray(tr.senses) ? tr.senses : []
    for (var g = 0; g < groups.length && view.translations.length < MAX_TRANSLATION_SENSES; g++) {
      var grp = groups[g]
      if (!grp || !Array.isArray(grp.translations)) continue
      var items = []
      for (var k = 0; k < grp.translations.length && items.length < MAX_TRANSLATIONS; k++) {
        var t = grp.translations[k]
        if (!t || typeof t.word !== "string") continue
        var word = clean(t.word, MAX_WORD)
        if (!word) continue
        var gender = typeof t.gender === "string" && GENDERS[t.gender] ? t.gender : ""
        items.push({ word: word, gender: gender })
      }
      if (items.length)
        view.translations.push({ pos: clean(grp.pos_label, 32), indicator: clean(grp.indicator, 60), items: items })
    }
  }

  // Definitions come last: a French sense whose gloss is the translation
  // already shown for the same part of speech would only repeat it.
  if (def) {
    var senses = Array.isArray(def.senses) ? def.senses : []
    for (var i = 0; i < senses.length && view.definitions.length < MAX_DEFINITIONS; i++) {
      var d = senses[i]
      if (!d || typeof d.gloss !== "string") continue
      var gloss = clean(d.gloss, MAX_TEXT)
      var pos = clean(d.pos_label, 32)
      if (gloss && !repeatsTranslation(view.translations, pos, gloss)) view.definitions.push({ pos: pos, gloss: gloss })
    }
  }

  var syn = firstCard(cards, "synonyms")
  if (syn) view.synonyms = strings(syn.words, MAX_SYNONYMS, MAX_WORD)

  if (!view.headword && doc.query) view.headword = clean(doc.query, MAX_WORD)
  return view
}

function firstTranslation(view) {
  if (!view || !view.translations.length) return ""
  return view.translations[0].items[0].word
}

// The command line run inside the floating terminal. The presentation wrapper
// pastes its arguments into a bash -c string, so every dynamic piece is
// quoted; the word is a validated suggestion (no leading "-").
function shellQuote(value) {
  return "'" + String(value === null || value === undefined ? "" : value).replace(/'/g, "'\\''") + "'"
}

function terminalCommand(bin, word, lang) {
  if (!canLookup(word) || !LANG_RE.test(lang)) return ""
  return shellQuote(bin) + " " + shellQuote(word) + " -l " + shellQuote(lang) + " --to " + shellQuote(targetLang(lang))
}

// Request guard: an id per request, only the latest one counts.
function createTracker() {
  var latest = 0
  return {
    begin: function() { latest += 1; return latest },
    cancel: function() { latest += 1 },
    isCurrent: function(id) { return id === latest }
  }
}

// Selection index after moving by delta in a list of count (wraps).
function moveIndex(current, delta, count) {
  if (count <= 0) return 0
  return ((current + delta) % count + count) % count
}

// ---------------------------------------------------------------------------
// Copy lookup: a small popup under the pointer after a word is copied.
// The clipboard can hold anything (passwords included), so the text is
// filtered here before it goes anywhere, and nothing in this file logs it.

var COPY_MAX_CHARS = 48
var COPY_MAX_WORDS = 3
var COPY_DEBOUNCE_MS = 250
var COPY_REPEAT_MS = 2000
var POPUP_SHOW_MS = 6000
var POPUP_WIDTH = 360
var POPUP_GAP = 14
var POPUP_EDGE = 8
var POPUP_FAR_PX = 150
var POPUP_DEFINITION_MAX = 90

// Qt's JS engine has no \p{L}, so characters are classified by code point.
// A letter is a cased character (Latin, Greek, Cyrillic, ...) or a code point
// in a letter-bearing block of an uncased script; a mark is a combining mark.
// Everything else (ASCII symbols, digits, emoji, punctuation blocks, private
// use, surrogates, fullwidth forms) is neither.
// Punctuation that may wrap a copied word: quotes, brackets, sentence marks.
var TRIM_CHARS = " '‘’“”«»\"()[].,;:!?…–—*-"

function isDigitCode(c) {
  return (c >= 0x30 && c <= 0x39) || (c >= 0x660 && c <= 0x669) || (c >= 0x6f0 && c <= 0x6f9)
    || (c >= 0x966 && c <= 0x96f) || (c >= 0xff10 && c <= 0xff19)
}

function isMarkCode(c) {
  return (c >= 0x300 && c <= 0x36f) || (c >= 0x483 && c <= 0x489) || (c >= 0x591 && c <= 0x5bd)
    || (c >= 0x610 && c <= 0x61a) || (c >= 0x64b && c <= 0x65f) || (c >= 0x900 && c <= 0x903)
    || (c >= 0x93a && c <= 0x94f) || (c >= 0x1ab0 && c <= 0x1aff) || (c >= 0x1dc0 && c <= 0x1dff)
    || (c >= 0x20d0 && c <= 0x20ff)
}

function isLetterChar(ch) {
  var c = ch.charCodeAt(0)
  if (c < 0x80) return (c >= 0x41 && c <= 0x5a) || (c >= 0x61 && c <= 0x7a)
  if (c < 0xc0) return false              // Latin-1 punctuation, symbols, ª º µ
  if (c === 0xd7 || c === 0xf7) return false
  if (isMarkCode(c) || isDigitCode(c)) return false
  if (ch.toLowerCase() !== ch.toUpperCase() || c === 0xdf) return true
  return (c >= 0x5d0 && c <= 0x5ea) || (c >= 0x620 && c <= 0x64a) || (c >= 0x671 && c <= 0x6d3)
    || (c >= 0x904 && c <= 0x939) || (c >= 0xe01 && c <= 0xe30) || (c >= 0x3041 && c <= 0x30ff)
    || (c >= 0x3400 && c <= 0x4dbf) || (c >= 0x4e00 && c <= 0x9fff) || (c >= 0xac00 && c <= 0xd7a3)
}

function isLowerChar(ch) {
  return isLetterChar(ch) && ch === ch.toLowerCase() && ch !== ch.toUpperCase()
}

function isUpperChar(ch) {
  return isLetterChar(ch) && ch === ch.toUpperCase() && ch !== ch.toLowerCase()
}

// The word to look up for copied text, or "" when it must be ignored.
// Rejected: more than 48 characters, a newline or tab or control character, a
// leading "-", digits or any symbol (URLs, paths, identifiers, code, passwords
// with punctuation), more than 3 words, camelCase. Surrounding whitespace and
// punctuation are trimmed first.
function copyCandidate(raw) {
  if (typeof raw !== "string" || raw.length === 0 || raw.length > 4 * COPY_MAX_CHARS) return ""
  var s = raw.replace(/^\s+|\s+$/g, "")
  if (s.length === 0 || s.charAt(0) === "-" || s.indexOf("()") >= 0) return ""
  var chars = s.split("")
  var start = 0
  var end = chars.length
  while (start < end && TRIM_CHARS.indexOf(chars[start]) >= 0) start++
  while (end > start && TRIM_CHARS.indexOf(chars[end - 1]) >= 0) end--
  chars = chars.slice(start, end)
  if (chars.length === 0 || chars.length > COPY_MAX_CHARS) return ""

  var words = 1
  var wordHasLetter = false
  var prev = ""
  for (var i = 0; i < chars.length; i++) {
    var ch = chars[i]
    var c = ch.charCodeAt(0)
    if (ch === " ") {
      if (!wordHasLetter) return ""      // "  ", "- -", leading or doubled space
      words++
      wordHasLetter = false
    } else if (isLetterChar(ch)) {
      if (isLowerChar(prev) && isUpperChar(ch)) return ""   // fooBar
      wordHasLetter = true
    } else if (!(isMarkCode(c) || ch === "'" || c === 0x2019 || ch === "-")) {
      return ""
    }
    prev = ch
  }
  if (!wordHasLetter || words > COPY_MAX_WORDS) return ""
  var out = chars.join("")
  return canLookup(out) ? out : ""
}

// The same text again within the window is a repeat (a double Ctrl+C), not news.
function isRepeatCopy(lastText, lastAt, text, now, windowMs) {
  if (!lastText || lastText !== text) return false
  return now - lastAt < (windowMs === undefined ? COPY_REPEAT_MS : windowMs)
}

// Only a real dictionary word counts, never a prefix of one: the top
// suggestion of `qamus suggest <text> --limit 1 --json`, or null.
function copyTarget(parsed) {
  if (!parsed || parsed.state !== "ok" || !parsed.suggestions.length) return null
  var top = parsed.suggestions[0]
  return top.matched === "exact" || top.matched === "inflection" ? top : null
}

// The copy-lookup switch lives in this plugin's shell.json entry; absent means on.
function copyLookupEnabled(entry) {
  return !(entry && typeof entry === "object" && entry.copyLookup === false)
}

// New state for a {"popup": ...} command.
function nextCopyLookup(current, command) {
  if (command === "on") return true
  if (command === "off") return false
  return !current
}

// The card: headword + IPA, the first translation group, and one short
// definition line when it says something the translations do not. `view` is
// a buildView() result.
function popupModel(view) {
  if (!view || !view.headword || !view.translations.length) return null
  var group = view.translations[0]
  var definition = ""
  for (var i = 0; i < view.definitions.length; i++) {
    var gloss = view.definitions[i].gloss
    if (gloss.toLowerCase() === view.headword.toLowerCase()) continue
    if (repeatsTranslation([group], "", gloss)) continue
    definition = clean(gloss, POPUP_DEFINITION_MAX)
    break
  }
  return {
    headword: view.headword,
    lang: view.lang,
    ipa: view.ipa,
    pos: group.pos,
    indicator: group.indicator,
    items: group.items,
    definition: definition
  }
}

// `hyprctl cursorpos -j` -> {x, y} (logical global coordinates) or null.
function parseCursor(text) {
  var doc = parseJson(text)
  if (!doc || typeof doc.x !== "number" || typeof doc.y !== "number") return null
  if (!isFinite(doc.x) || !isFinite(doc.y)) return null
  return { x: doc.x, y: doc.y }
}

// `hyprctl monitors -j` -> monitors with their logical rectangle.
function parseMonitors(text) {
  var out = []
  if (typeof text !== "string" || text.length === 0 || text.length > MAX_OUTPUT) return out
  var list
  try { list = JSON.parse(text) } catch (e) { return out }
  if (!Array.isArray(list)) return out
  for (var i = 0; i < list.length && out.length < 16; i++) {
    var m = list[i]
    if (!m || typeof m.name !== "string" || typeof m.x !== "number" || typeof m.y !== "number") continue
    var scale = typeof m.scale === "number" && m.scale > 0 ? m.scale : 1
    var w = Number(m.width), h = Number(m.height)
    if (!(w > 0) || !(h > 0)) continue
    // Rotated by 90 or 270 degrees: the logical width is the physical height.
    if (m.transform === 1 || m.transform === 3 || m.transform === 5 || m.transform === 7) { var t = w; w = h; h = t }
    out.push({ name: clean(m.name, 40), x: m.x, y: m.y, width: w / scale, height: h / scale })
  }
  return out
}

// The monitor whose logical rectangle holds the pointer (else the nearest).
function monitorAt(monitors, pointer) {
  var best = null
  var bestDistance = Infinity
  for (var i = 0; i < monitors.length; i++) {
    var m = monitors[i]
    var dx = pointer.x < m.x ? m.x - pointer.x : (pointer.x > m.x + m.width ? pointer.x - m.x - m.width : 0)
    var dy = pointer.y < m.y ? m.y - pointer.y : (pointer.y > m.y + m.height ? pointer.y - m.y - m.height : 0)
    var d = dx * dx + dy * dy
    if (d < bestDistance) { best = m; bestDistance = d }
  }
  return best
}

// Top-left of the popup in monitor-local logical pixels: a few pixels below
// the pointer and centred on it, kept fully on the monitor, flipped above the
// pointer when it does not fit below.
function placePopup(pointer, monitor, size) {
  var gap = POPUP_GAP
  var edge = POPUP_EDGE
  var px = pointer.x - monitor.x
  var py = pointer.y - monitor.y
  var w = Math.min(size.width, Math.max(0, monitor.width - 2 * edge))
  var h = Math.min(size.height, Math.max(0, monitor.height - 2 * edge))
  var x = Math.round(px - w / 2)
  x = Math.max(edge, Math.min(x, monitor.width - w - edge))
  var above = py + gap + h + edge > monitor.height
  var y = above ? py - gap - h : py + gap
  y = Math.round(Math.max(edge, Math.min(y, monitor.height - h - edge)))
  return { x: x, y: y, width: w, height: h, above: above }
}

// The pointer moved far enough from where the popup appeared to dismiss it.
function pointerFar(origin, now, maxDistance) {
  var dx = now.x - origin.x
  var dy = now.y - origin.y
  return Math.sqrt(dx * dx + dy * dy) > (maxDistance === undefined ? POPUP_FAR_PX : maxDistance)
}
