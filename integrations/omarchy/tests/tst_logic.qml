import QtQuick
import QtTest
import "../src/Logic.js" as Logic

TestCase {
  name: "QamusLogic"

  readonly property string maison: JSON.stringify({
    schema: 2, query: "maison", found: true, more: ["--en", "--def"],
    cards: [
      { kind: "definition", lang: "fr", headword: "maison", pronunciations: [{ ipa: "/mɛ.zɔ̃/" }, { ipa: "/me.zɔ̃/" }],
        senses: [{ pos_label: "feminine noun", gloss: "house" }, { pos_label: "adjective", gloss: "homemade" }] },
      { kind: "synonyms", lang: "fr", words: ["demeure", "logis"] },
      { kind: "translation", source_lang: "fr", target_lang: "en",
        senses: [{ pos_label: "feminine noun", indicator: "building", translations: [{ word: "house" }, { word: "home", gender: "m" }] },
                 { pos_label: "adjective", translations: [{ word: "homemade", labels: ["invariable"] }] }] }
    ]
  })

  function test_payload() {
    compare(Logic.parsePayload('{"query":"maison"}').query, "maison")
    compare(Logic.parsePayload('').query, "")
    compare(Logic.parsePayload('not json').query, "")
    compare(Logic.parsePayload('{"query":5}').query, "")
    compare(Logic.parsePayload('[]').query, "")
    compare(Logic.parsePayload('{"query":"a\\nb\\u0000c"}').query, "a b c")
    compare(Logic.parsePayload(JSON.stringify({ query: "x".repeat(500) })).query.length, 100)
    compare(Logic.parsePayload("{" + " ".repeat(5000) + "}").query, "")
  }

  function test_canLookup() {
    verify(Logic.canLookup("house"))
    verify(!Logic.canLookup(""))
    verify(!Logic.canLookup("--help"))
    verify(!Logic.canLookup("-x"))
  }

  function test_suggestions() {
    var ok = JSON.stringify({ schema: 2, query: "hou", suggestions: [
      { word: "house", lang: "en", matched: "prefix" },
      { word: "house", lang: "en", matched: "exact" },
      { word: "housse", lang: "fr", matched: "weird" },
      { word: "--evil", lang: "en", matched: "prefix" },
      { word: "x", lang: "EN; rm", matched: "prefix" },
      { word: 4, lang: "en" },
      null
    ] })
    var r = Logic.parseSuggestions(ok, 0)
    compare(r.state, "ok")
    compare(r.suggestions.length, 2)
    compare(r.suggestions[0].word, "house")
    compare(r.suggestions[1].matched, "prefix")
    compare(Logic.parseSuggestions('{"schema":2,"query":"zz","suggestions":[]}', 0).state, "empty")
  }

  function test_suggestionsCapped() {
    var list = []
    for (var i = 0; i < 50; i++) list.push({ word: "w" + i, lang: "en", matched: "prefix" })
    var r = Logic.parseSuggestions(JSON.stringify({ suggestions: list }), 0)
    compare(r.suggestions.length, 8)
  }

  function test_suggestionErrors() {
    var e = Logic.parseSuggestions('{"schema":2,"found":false,"error":{"kind":"no_pack","message":"no pack"}}', 2)
    compare(e.state, "error")
    compare(e.error.kind, "no_pack")
    compare(Logic.parseSuggestions("error: unrecognized subcommand", 2).error.kind, "unreadable")
    compare(Logic.parseSuggestions("", -1).state, "error")
    compare(Logic.parseSuggestions('{"suggestions":[]}', 1).state, "error")
    compare(Logic.parseSuggestions("{" + "x".repeat(300000) + "}", 0).state, "error")
  }

  function test_preview() {
    var r = Logic.parsePreview(maison, 0)
    compare(r.state, "ok")
    compare(r.view.headword, "maison")
    compare(r.view.lang, "fr")
    compare(r.view.targetLang, "en")
    compare(r.view.ipa, "/mɛ.zɔ̃/   /me.zɔ̃/")
    compare(r.view.translations.length, 2)
    compare(r.view.translations[0].indicator, "building")
    compare(r.view.translations[0].items[1].gender, "m")
    compare(r.view.definitions.length, 0)   // both glosses repeat a translation
    compare(r.view.synonyms.length, 2)
    compare(Logic.firstTranslation(r.view), "house")
  }

  function test_definitionsRepeatingTranslationsAreHidden() {
    var doc = { found: true, cards: [
      { kind: "definition", lang: "fr", headword: "x", senses: [
        { pos_label: "noun", gloss: " HOUSE " },
        { pos_label: "adjective", gloss: "house" },
        { pos_label: "noun", gloss: "a building for living in" }] },
      { kind: "translation", source_lang: "fr", target_lang: "en",
        senses: [{ pos_label: "noun", translations: [{ word: "house" }] }] }
    ] }
    var d = Logic.parsePreview(JSON.stringify(doc), 0).view.definitions
    // same pos + same gloss (case/space-insensitive) hidden; other pos kept
    compare(d.length, 2)
    compare(d[0].pos, "adjective")
    compare(d[1].gloss, "a building for living in")
    // English entries: definitions differ from the French translations
    doc.cards[0].lang = "en"
    doc.cards[1].target_lang = "fr"
    doc.cards[1].senses[0].translations = [{ word: "maison" }]
    compare(Logic.parsePreview(JSON.stringify(doc), 0).view.definitions.length, 3)
  }

  function test_previewAccents() {
    var doc = { found: true, cards: [{ kind: "definition", lang: "en", headword: "run",
      pronunciations: [{ ipa: "/ɹʌn/", accents: ["BrE", "AmE"] }], senses: [] }] }
    compare(Logic.parsePreview(JSON.stringify(doc), 0).view.ipa, "BrE/AmE /ɹʌn/")
  }

  function test_previewStates() {
    compare(Logic.parsePreview('{"schema":2,"found":false,"query":"zzz"}', 1).state, "notfound")
    compare(Logic.parsePreview('{"schema":2,"found":false,"error":{"kind":"pack","message":"bad"}}', 2).error.kind, "pack")
    compare(Logic.parsePreview("garbage", 0).state, "error")
    compare(Logic.parsePreview(maison, 3).state, "error")
    compare(Logic.firstTranslation(null), "")
    compare(Logic.firstTranslation(Logic.parsePreview('{"found":true,"cards":[]}', 0).view), "")
  }

  function test_markupStaysData() {
    // Markup-shaped input is kept as literal characters (the QML shows it with
    // Text.PlainText) and bounded; control characters are removed.
    var evil = '<img src="https://example.invalid/t">'
    var doc = { found: true, cards: [
      { kind: "definition", lang: "en", headword: evil, pronunciations: [{ ipa: evil }],
        senses: [{ pos_label: "<b>n</b>", gloss: evil + "\u0007\n" + "y".repeat(1000) }] },
      { kind: "translation", source_lang: "en", target_lang: "fr",
        senses: [{ pos_label: evil, indicator: evil, translations: [{ word: evil, gender: "<i>m</i>" }] }] }
    ] }
    var v = Logic.parsePreview(JSON.stringify(doc), 0).view
    compare(v.headword, evil)
    compare(v.translations[0].items[0].word, evil)
    compare(v.translations[0].items[0].gender, "")
    verify(v.definitions[0].gloss.length <= 160)
    verify(v.definitions[0].gloss.indexOf("\u0007") < 0)
    verify(v.definitions[0].gloss.indexOf("\n") < 0)
    var s = Logic.parseSuggestions(JSON.stringify({ suggestions: [{ word: evil, lang: "en" }] }), 0)
    compare(s.suggestions[0].word, evil)
  }

  function test_terminalCommand() {
    compare(Logic.terminalCommand("qamus", "maison", "fr"), "'qamus' 'maison' -l 'fr' --to 'en'")
    compare(Logic.terminalCommand("qamus", "house", "en"), "'qamus' 'house' -l 'en' --to 'fr'")
    compare(Logic.terminalCommand("qamus", "it's $(id)", "en"), "'qamus' 'it'\\''s $(id)' -l 'en' --to 'fr'")
    compare(Logic.terminalCommand("qamus", "--help", "en"), "")
    compare(Logic.terminalCommand("qamus", "x", "en; rm"), "")
  }

  function test_tracker() {
    var t = Logic.createTracker()
    var a = t.begin()
    verify(t.isCurrent(a))
    var b = t.begin()
    verify(!t.isCurrent(a))
    verify(t.isCurrent(b))
    t.cancel()
    verify(!t.isCurrent(b))
  }

  function test_moveIndex() {
    compare(Logic.moveIndex(0, 1, 3), 1)
    compare(Logic.moveIndex(2, 1, 3), 0)
    compare(Logic.moveIndex(0, -1, 3), 2)
    compare(Logic.moveIndex(0, 1, 0), 0)
  }
}
