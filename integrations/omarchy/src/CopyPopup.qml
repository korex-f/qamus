import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Logic.js" as Logic

// Copy lookup: copy a word anywhere and a small card appears under the mouse
// pointer. One `wl-paste --watch` process (running only while the setting is
// on) prints a marker line per clipboard change; the text itself is read once,
// bounded to 256 bytes, filtered in Logic.js, and looked up offline. Nothing
// the clipboard held is ever logged or written anywhere, and passwords
// (x-kde-passwordManagerHint) are skipped before the text is even read.
// The card is a layer-shell surface with no keyboard focus, so the app you
// copied from keeps it. Every command is an argv array.
Item {
  id: root

  property var shell: null
  property string bin: "qamus"
  property string pluginId: ""
  // The full overlay is open: do not pop up over it.
  property bool suspended: false

  // The setting (shell.json entry: "copyLookup": false turns it off).
  property bool lookupEnabled: true
  property var entry: ({})

  // Card state.
  property bool showing: false
  property bool revealed: false
  property var model: null
  property var origin: ({ x: 0, y: 0 })
  property var monitor: null
  property var pendingPointer: null

  property string lastWord: ""
  property real lastAt: 0
  property real watchStartedAt: 0

  readonly property string shellJson: Quickshell.env("HOME") + "/.config/omarchy/shell.json"

  // Password-manager hint first (exit 3, nothing read), then the text, cut at
  // 256 bytes. Constant script: clipboard text is never part of a command.
  readonly property var readCommand: ["sh", "-c",
    "timeout 2 wl-paste --list-types 2>/dev/null | grep -qx x-kde-passwordManagerHint && exit 3; " +
    "timeout 2 wl-paste --type text --no-newline 2>/dev/null | head -c 256"]

  Translations { id: strings; directory: Qt.resolvedUrl("../i18n") }

  property var readTracker: Logic.createTracker()
  property var lookupTracker: Logic.createTracker()
  property var readProc: null
  property var lookupProc: null

  // ------------------------------------------------------------ setting

  // {"popup": "toggle"|"on"|"off"} from a keybind: flip the setting, say so.
  function command(name) {
    var next = Logic.nextCopyLookup(root.lookupEnabled, name)
    root.applySetting(next)
    Quickshell.execDetached(["omarchy-notification-send", "--transient", "-t", "1500", "qamus",
      next ? strings.t("copyLookup.on") : strings.t("copyLookup.off")])
  }

  function applySetting(on) {
    root.lookupEnabled = on
    if (!on) root.reset()
    var saved = Object.assign({}, root.entry)
    saved.copyLookup = on
    delete saved.id
    root.entry = saved
    if (!(root.shell && typeof root.shell.updateEntryInline === "function"
          && root.shell.updateEntryInline(root.pluginId, saved)))
      console.warn("qamus: could not save the copy-lookup setting")
  }

  function parseEntry() {
    var raw = ""
    try { raw = String(settingsFile.text() || "") } catch (e) { raw = "" }
    if (raw.length === 0 || raw.length > 4194304) return
    try {
      var parsed = JSON.parse(raw)
      var list = parsed && Array.isArray(parsed.plugins) ? parsed.plugins : []
      for (var i = 0; i < list.length; i++) {
        if (list[i] && String(list[i].id || "") === root.pluginId) {
          root.entry = list[i]
          root.lookupEnabled = Logic.copyLookupEnabled(list[i])
          return
        }
      }
      root.entry = {}
      root.lookupEnabled = true
    } catch (e) {}
  }

  FileView {
    id: settingsFile
    path: root.shellJson
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: root.parseEntry()
  }

  // ------------------------------------------------------------ watcher

  Process {
    id: watcher
    // The initial marker (the clipboard as it already is) fires right after start.
    running: root.lookupEnabled
    command: ["setpriv", "--pdeathsig", "TERM", "wl-paste", "--type", "text", "--watch", "echo", "c"]
    onStarted: root.watchStartedAt = Date.now()
    stdout: SplitParser {
      onRead: root.marker()
    }
    onExited: if (root.lookupEnabled) watchRestart.restart()
  }

  Timer {
    id: watchRestart
    interval: 3000
    onTriggered: if (root.lookupEnabled && !watcher.running) watcher.running = true
  }

  function marker() {
    if (!root.lookupEnabled || root.suspended) return
    if (Date.now() - root.watchStartedAt < 800) return
    debounce.restart()
  }

  Timer {
    id: debounce
    interval: Logic.COPY_DEBOUNCE_MS
    onTriggered: root.startRead()
  }

  // ------------------------------------------------------------ lookup

  function startRead() {
    if (!root.lookupEnabled || root.suspended) return
    root.killProc(root.readProc)
    root.killProc(root.lookupProc)
    lookupTracker.cancel()
    var id = readTracker.begin()
    root.pendingPointer = null
    // The pointer is where the word is right now; read it in parallel.
    root.spawn("cursor", id, ["hyprctl", "cursorpos", "-j"])
    root.readProc = root.spawn("read", id, root.readCommand)
  }

  function killProc(proc) {
    if (proc && proc.running) proc.running = false
  }

  function spawn(kind, id, argv) {
    var proc = procComponent.createObject(root, { kind: kind, reqId: id, command: argv })
    proc.running = true
    return proc
  }

  function finished(kind, id, code, output) {
    if (kind === "poll") {
      pollBusy = false
      if (!root.showing) return
      var now = Logic.parseCursor(output)
      if (now && Logic.pointerFar(root.origin, now)) root.hide()
      return
    }
    if (kind === "cursor") {
      if (readTracker.isCurrent(id)) root.pendingPointer = Logic.parseCursor(output)
      return
    }
    if (kind === "read") {
      if (!readTracker.isCurrent(id) || code !== 0) return
      var word = Logic.copyCandidate(output)
      if (!word) return
      var now2 = Date.now()
      if (Logic.isRepeatCopy(root.lastWord, root.lastAt, word, now2)) return
      root.lastWord = word
      root.lastAt = now2
      var lid = lookupTracker.begin()
      root.lookupProc = root.spawn("suggest", lid, [root.bin, "suggest", word, "--limit", "1", "--json"])
      return
    }
    if (!lookupTracker.isCurrent(id)) return
    if (kind === "suggest") {
      var target = Logic.copyTarget(Logic.parseSuggestions(output, code))
      if (!target) return
      root.lookupProc = root.spawn("preview", id, [root.bin, target.word, "-l", target.lang, "--offline", "--json"])
    } else if (kind === "preview") {
      var parsed = Logic.parsePreview(output, code)
      var card = parsed.state === "ok" ? Logic.popupModel(parsed.view) : null
      if (!card || !root.pendingPointer) return
      root.model = card
      root.origin = root.pendingPointer
      root.spawn("monitors", id, ["hyprctl", "monitors", "-j"])
    } else if (kind === "monitors") {
      var mon = Logic.monitorAt(Logic.parseMonitors(output), root.origin)
      if (mon && root.model) root.show(mon)
    }
  }

  // ------------------------------------------------------------ card

  property bool pollBusy: false

  function show(mon) {
    root.monitor = mon
    root.revealed = false
    root.showing = true
    hideTimer.restart()
    Qt.callLater(function() { root.revealed = root.showing })
  }

  function hide() {
    root.showing = false
    root.revealed = false
    hideTimer.stop()
  }

  // Disabled or reset: no card, nothing in flight.
  function reset() {
    debounce.stop()
    readTracker.cancel()
    lookupTracker.cancel()
    root.killProc(root.readProc)
    root.killProc(root.lookupProc)
    root.hide()
  }

  onSuspendedChanged: if (suspended) root.reset()

  function openFull() {
    var word = root.model ? root.model.headword : ""
    root.hide()
    if (word && root.shell && typeof root.shell.summon === "function")
      root.shell.summon(root.pluginId, JSON.stringify({ query: word }))
  }

  Timer {
    id: hideTimer
    interval: Logic.POPUP_SHOW_MS
    onTriggered: root.hide()
  }

  // Only while the card shows.
  Timer {
    id: pollTimer
    interval: 250
    repeat: true
    running: root.showing
    onTriggered: {
      if (root.pollBusy) return
      root.pollBusy = true
      root.spawn("poll", 0, ["hyprctl", "cursorpos", "-j"])
    }
  }

  Component {
    id: procComponent
    Process {
      id: proc
      property string kind: ""
      property int reqId: 0
      property int code: -1
      property string output: ""
      property bool exited: false
      property bool collected: false

      stdout: StdioCollector {
        waitForEnd: true
        onStreamFinished: {
          proc.output = text
          proc.collected = true
          proc.maybeDone()
        }
      }
      onExited: function(exitCode, exitStatus) {
        proc.code = exitStatus === 0 ? exitCode : -1
        proc.exited = true
        proc.maybeDone()
      }
      function maybeDone() {
        if (!proc.exited || !proc.collected) return
        root.finished(proc.kind, proc.reqId, proc.code, proc.output)
        proc.destroy()
      }
    }
  }

  readonly property var targetScreen: {
    if (!monitor) return null
    for (var i = 0; i < Quickshell.screens.length; i++)
      if (Quickshell.screens[i].name === monitor.name) return Quickshell.screens[i]
    return null
  }

  readonly property int cardWidth: Style.space(Logic.POPUP_WIDTH)
  readonly property int cardHeight: content.implicitHeight + Style.spacing.panelPadding * 2
  readonly property var placement: monitor
    ? Logic.placePopup(origin, monitor, { width: cardWidth, height: cardHeight })
    : { x: 0, y: 0, width: cardWidth, height: cardHeight }

  PanelWindow {
    id: popup
    visible: root.showing && root.targetScreen !== null
    screen: root.targetScreen
    anchors { top: true; left: true }
    margins { left: root.placement.x; top: root.placement.y }
    implicitWidth: root.placement.width
    implicitHeight: root.placement.height
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.namespace: "omarchy-qamus-popup"
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.None

    BorderSurface {
      id: card
      anchors.fill: parent
      radius: Style.cornerRadius
      color: Commons.Color.menu.background
      borderSpec: Border.surfaceSpec("menu", "border", Commons.Color.menu.border, Math.max(1, Style.space(2)))
      padding: Style.spacing.panelPadding
      opacity: root.revealed ? 1 : 0
      Behavior on opacity { NumberAnimation { duration: Style.duration(150); easing.type: Easing.OutCubic } }

      MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: root.openFull()
      }

      Column {
        id: content
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.leftMargin: card.contentLeftInset
        anchors.rightMargin: card.contentRightInset
        anchors.topMargin: card.contentTopInset
        spacing: Style.space(4)

        Row {
          width: parent.width
          spacing: Style.space(8)
          Text {
            id: headword
            textFormat: Text.PlainText
            text: root.model ? root.model.headword : ""
            color: Commons.Color.menu.text
            font.family: Style.font.menuFamily
            font.pixelSize: Style.font.heading
            font.bold: true
            elide: Text.ElideRight
            width: Math.min(implicitWidth, content.width)
          }
          Text {
            textFormat: Text.PlainText
            visible: text !== ""
            text: root.model ? root.model.ipa : ""
            color: Commons.Color.menu.text
            opacity: 0.6
            anchors.verticalCenter: headword.verticalCenter
            font.family: Style.font.menuFamily
            font.pixelSize: Style.font.bodySmall
            elide: Text.ElideRight
            width: Math.max(0, content.width - headword.width - Style.space(8))
          }
        }

        Text {
          textFormat: Text.PlainText
          width: parent.width
          visible: text !== ""
          text: root.model ? root.model.pos + (root.model.indicator ? "  (" + root.model.indicator + ")" : "") : ""
          color: Commons.Color.menu.text
          opacity: 0.55
          font.family: Style.font.menuFamily
          font.pixelSize: Style.font.bodySmall
          elide: Text.ElideRight
        }

        Flow {
          width: parent.width
          spacing: Style.space(6)
          Repeater {
            model: root.model ? root.model.items : []
            delegate: Row {
              required property var modelData
              spacing: Style.space(3)
              Text {
                textFormat: Text.PlainText
                text: parent.modelData.word
                color: Commons.Color.menu.text
                font.family: Style.font.menuFamily
                font.pixelSize: Style.font.title
                font.bold: true
              }
              Text {
                textFormat: Text.PlainText
                visible: parent.modelData.gender !== ""
                text: parent.modelData.gender
                color: Commons.Color.menu.text
                opacity: 0.55
                font.family: Style.font.menuFamily
                font.pixelSize: Style.font.bodySmall
                font.italic: true
              }
            }
          }
        }

        Text {
          textFormat: Text.PlainText
          width: parent.width
          visible: text !== ""
          text: root.model ? root.model.definition : ""
          color: Commons.Color.menu.text
          opacity: 0.8
          wrapMode: Text.Wrap
          maximumLineCount: 2
          elide: Text.ElideRight
          font.family: Style.font.menuFamily
          font.pixelSize: Style.font.bodySmall
        }
      }
    }
  }
}
