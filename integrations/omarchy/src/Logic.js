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
  var out = { query: "" }
  if (typeof raw !== "string" || raw.length === 0 || raw.length > 4096) return out
  try {
    var data = JSON.parse(raw)
    if (data && typeof data === "object" && typeof data.query === "string")
      out.query = clean(data.query, MAX_QUERY)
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
