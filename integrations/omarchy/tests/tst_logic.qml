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

  function test_copyCandidateAccepts() {
    compare(Logic.copyCandidate("maison"), "maison")
    compare(Logic.copyCandidate("house"), "house")
    compare(Logic.copyCandidate("  house\n"), "house")
    compare(Logic.copyCandidate("l'homme"), "l'homme")
    compare(Logic.copyCandidate("l’homme"), "l’homme")
    compare(Logic.copyCandidate("c'est-à-dire"), "c'est-à-dire")
    compare(Logic.copyCandidate("run away"), "run away")
    compare(Logic.copyCandidate("élève"), "élève")
    compare(Logic.copyCandidate("Straße"), "Straße")
    compare(Logic.copyCandidate("книга"), "книга")
    compare(Logic.copyCandidate("café au lait"), "café au lait")
    // surrounding punctuation is trimmed
    compare(Logic.copyCandidate("\"maison\","), "maison")
    compare(Logic.copyCandidate("(house)."), "house")
    compare(Logic.copyCandidate("«maison»"), "maison")
    compare(Logic.copyCandidate("Maison"), "Maison")
    compare(Logic.copyCandidate("NASA"), "NASA")
  }

  function test_copyCandidateRejects() {
    var bad = [
      "", "   ", "\n",
      "hunter2!", "P@ssw0rd", "abc123", "123456", "3.14", "2026-12-09",
      "https://example.com/x?y=1", "example.com", "www.example.com", "user@example.com", "/etc/passwd", "~/bin",
      "foo_bar", "fooBar", "fooBar()", "foo()", "a.b", "x = 1", "{x}", "<b>maison</b>", "<img src=x>", "$HOME", "a+b",
      "line one\nline two", "maison\nhouse", "maison\thouse",
      "-rf", "--help", "-maison", "  -x",
      "one two three four", "the quick brown fox",
      "a".repeat(49), "word ".repeat(12),
      "'", "-", "- -", "' '", "maison  house",
      "😀", "maison 😀", "ma\u0000ison"
    ]
    for (var i = 0; i < bad.length; i++)
      compare(Logic.copyCandidate(bad[i]), "", "should reject: " + JSON.stringify(bad[i]))
    compare(Logic.copyCandidate(null), "")
    compare(Logic.copyCandidate(undefined), "")
    compare(Logic.copyCandidate(42), "")
  }

  function test_copyCandidateLimits() {
    compare(Logic.copyCandidate("a".repeat(48)), "a".repeat(48))
    compare(Logic.copyCandidate("a".repeat(49)), "")
    compare(Logic.copyCandidate("one two three"), "one two three")
  }

  function test_copyCandidateStaysPlain() {
    // Markup-shaped text never survives the filter, so it never reaches a Text.
    compare(Logic.copyCandidate("<b>bold</b>"), "")
    compare(Logic.copyCandidate("&lt;b&gt;"), "")
    compare(Logic.copyCandidate("<img src=\"https://example.invalid/t\">"), "")
  }

  function test_repeatCopy() {
    verify(!Logic.isRepeatCopy("", 0, "maison", 100))
    verify(!Logic.isRepeatCopy("maison", 0, "house", 100))
    verify(Logic.isRepeatCopy("maison", 1000, "maison", 2500))
    verify(!Logic.isRepeatCopy("maison", 1000, "maison", 3000))
    verify(!Logic.isRepeatCopy("maison", 1000, "maison", 9000))
    verify(Logic.isRepeatCopy("maison", 1000, "maison", 1100, 500))
  }

  function test_copyTarget() {
    var parse = function(matched, word) {
      return Logic.parseSuggestions(JSON.stringify({ schema: 2, query: "q", suggestions: [{ word: word, lang: "fr", matched: matched }] }), 0)
    }
    compare(Logic.copyTarget(parse("exact", "maison")).word, "maison")
    compare(Logic.copyTarget(parse("inflection", "run")).word, "run")
    compare(Logic.copyTarget(parse("prefix", "maisonnette")), null)
    compare(Logic.copyTarget(parse("weird", "maisonnette")), null)
    compare(Logic.copyTarget(Logic.parseSuggestions("{\"suggestions\":[]}", 0)), null)
    compare(Logic.copyTarget(Logic.parseSuggestions("nope", 1)), null)
    compare(Logic.copyTarget(null), null)
  }

  function test_copyLookupSetting() {
    verify(Logic.copyLookupEnabled(undefined))
    verify(Logic.copyLookupEnabled({}))
    verify(Logic.copyLookupEnabled({ id: "x" }))
    verify(Logic.copyLookupEnabled({ copyLookup: true }))
    verify(!Logic.copyLookupEnabled({ copyLookup: false }))
    verify(Logic.copyLookupEnabled({ copyLookup: "no" }))
    verify(!Logic.nextCopyLookup(true, "toggle"))
    verify(Logic.nextCopyLookup(false, "toggle"))
    verify(Logic.nextCopyLookup(false, "on"))
    verify(!Logic.nextCopyLookup(true, "off"))
  }

  function test_popupPayload() {
    compare(Logic.parsePayload('{"popup":"toggle"}').popup, "toggle")
    compare(Logic.parsePayload('{"popup":"on"}').popup, "on")
    compare(Logic.parsePayload('{"popup":"off"}').popup, "off")
    compare(Logic.parsePayload('{"popup":"hack"}').popup, "")
    compare(Logic.parsePayload('{"popup":"toString"}').popup, "")
    compare(Logic.parsePayload('{"popup":1}').popup, "")
    compare(Logic.parsePayload('{"query":"maison"}').popup, "")
    compare(Logic.parsePayload('').popup, "")
  }

  function test_popupModel() {
    var view = Logic.parsePreview(maison, 0).view
    var m = Logic.popupModel(view)
    compare(m.headword, "maison")
    compare(m.lang, "fr")
    compare(m.ipa, "/mɛ.zɔ̃/   /me.zɔ̃/")
    compare(m.pos, "feminine noun")
    compare(m.indicator, "building")
    compare(m.items.length, 2)
    compare(m.items[1].gender, "m")
    // "house" and "homemade" repeat translations: nothing to add
    compare(m.definition, "")

    var doc = JSON.stringify({ schema: 2, query: "run", found: true, cards: [
      { kind: "definition", lang: "en", headword: "run", pronunciations: [{ ipa: "/ɹʌn/", accents: ["BrE"] }],
        senses: [{ pos_label: "verb", gloss: "run" }, { pos_label: "verb", gloss: "To move swiftly on foot, <b>fast</b>" }] },
      { kind: "translation", source_lang: "en", target_lang: "fr",
        senses: [{ pos_label: "verb", translations: [{ word: "courir" }] }] }
    ] })
    var r = Logic.popupModel(Logic.parsePreview(doc, 0).view)
    compare(r.definition, "To move swiftly on foot, <b>fast</b>")
    compare(r.items[0].word, "courir")
    compare(Logic.popupModel(null), null)
    var noTr = Logic.parsePreview(JSON.stringify({ schema: 2, query: "x", found: true, cards: [{ kind: "definition", lang: "en", headword: "x", senses: [] }] }), 0).view
    compare(Logic.popupModel(noTr), null)
  }

  function test_popupDefinitionBounded() {
    var gloss = "w".repeat(300)
    var doc = JSON.stringify({ schema: 2, query: "a", found: true, cards: [
      { kind: "definition", lang: "en", headword: "a", senses: [{ pos_label: "noun", gloss: gloss }] },
      { kind: "translation", source_lang: "en", target_lang: "fr", senses: [{ pos_label: "noun", translations: [{ word: "b" }] }] }
    ] })
    verify(Logic.popupModel(Logic.parsePreview(doc, 0).view).definition.length <= 90)
  }

  function test_cursorAndMonitors() {
    compare(Logic.parseCursor('{"x": 960, "y": 553}').x, 960)
    compare(Logic.parseCursor('{"x": 1.5, "y": -3}').y, -3)
    compare(Logic.parseCursor('{"x": "a", "y": 1}'), null)
    compare(Logic.parseCursor('nope'), null)
    compare(Logic.parseCursor(''), null)
    var mons = Logic.parseMonitors(JSON.stringify([
      { name: "eDP-1", x: 0, y: 0, width: 3840, height: 2160, scale: 2, transform: 0 },
      { name: "DP-2", x: 1920, y: -200, width: 1080, height: 1920, scale: 1, transform: 1 },
      { name: "bad", x: 0, y: 0, width: 0, height: 0, scale: 1 },
      { x: 0 }
    ]))
    compare(mons.length, 2)
    compare(mons[0].width, 1920)
    compare(mons[0].height, 1080)
    compare(mons[1].width, 1920)
    compare(mons[1].height, 1080)
    compare(Logic.parseMonitors("nope").length, 0)
    compare(Logic.monitorAt(mons, { x: 100, y: 100 }).name, "eDP-1")
    compare(Logic.monitorAt(mons, { x: 2000, y: 100 }).name, "DP-2")
    // off every monitor: the nearest one
    compare(Logic.monitorAt(mons, { x: 5000, y: 100 }).name, "DP-2")
    compare(Logic.monitorAt([], { x: 0, y: 0 }), null)
  }

  function test_placePopup() {
    var mon = { name: "eDP-1", x: 0, y: 0, width: 1920, height: 1080 }
    var size = { width: 360, height: 120 }
    // centred, below the pointer
    var p = Logic.placePopup({ x: 960, y: 500 }, mon, size)
    compare(p.x, 780)
    compare(p.y, 514)
    verify(!p.above)
    // near the right edge: clamped
    p = Logic.placePopup({ x: 1910, y: 500 }, mon, size)
    compare(p.x, 1920 - 360 - 8)
    // near the left edge
    p = Logic.placePopup({ x: 3, y: 500 }, mon, size)
    compare(p.x, 8)
    // near the bottom: flipped above
    p = Logic.placePopup({ x: 960, y: 1050 }, mon, size)
    verify(p.above)
    compare(p.y, 1050 - 14 - 120)
    // bottom-right corner
    p = Logic.placePopup({ x: 1919, y: 1079 }, mon, size)
    verify(p.above)
    compare(p.x, 1552)
    verify(p.y + 120 <= 1080 - 8)
    // top-left corner
    p = Logic.placePopup({ x: 0, y: 0 }, mon, size)
    compare(p.x, 8)
    compare(p.y, 14)
    // second monitor offset (global coordinates in, local coordinates out)
    var right = { name: "DP-2", x: 1920, y: -200, width: 1920, height: 1080 }
    p = Logic.placePopup({ x: 2000, y: -190 }, right, size)
    compare(p.x, 8)
    compare(p.y, 24)
    p = Logic.placePopup({ x: 1920 + 960, y: -200 + 500 }, right, size)
    compare(p.x, 780)
    compare(p.y, 514)
    // a card bigger than the monitor is shrunk to fit, never off screen
    p = Logic.placePopup({ x: 100, y: 100 }, { name: "s", x: 0, y: 0, width: 300, height: 200 }, { width: 360, height: 400 })
    compare(p.width, 284)
    compare(p.height, 184)
    verify(p.x >= 8 && p.y >= 8 && p.x + p.width <= 292 && p.y + p.height <= 192)
  }

  function test_placeScaled() {
    // eDP-1 3840x2160 at scale 2 is a 1920x1080 logical monitor
    var mon = Logic.parseMonitors(JSON.stringify([{ name: "eDP-1", x: 0, y: 0, width: 3840, height: 2160, scale: 2, transform: 0 }]))[0]
    var p = Logic.placePopup({ x: 960, y: 553 }, mon, { width: 360, height: 100 })
    compare(p.x, 780)
    compare(p.y, 567)
    var f = Logic.placePopup({ x: 960, y: 1070 }, mon, { width: 360, height: 100 })
    verify(f.above)
    // fractional scale
    var m15 = Logic.parseMonitors(JSON.stringify([{ name: "A", x: 0, y: 0, width: 2880, height: 1800, scale: 1.5, transform: 0 }]))[0]
    compare(m15.width, 1920)
    compare(m15.height, 1200)
  }

  function test_pointerFar() {
    verify(!Logic.pointerFar({ x: 100, y: 100 }, { x: 100, y: 100 }))
    verify(!Logic.pointerFar({ x: 100, y: 100 }, { x: 200, y: 200 }))
    verify(Logic.pointerFar({ x: 100, y: 100 }, { x: 100, y: 260 }))
    verify(Logic.pointerFar({ x: 100, y: 100 }, { x: -100, y: -100 }))
    verify(Logic.pointerFar({ x: 0, y: 0 }, { x: 10, y: 0 }, 5))
  }
}
