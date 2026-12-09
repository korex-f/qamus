import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Logic.js" as Logic

// qamus dictionary overlay. Type a word, see suggestions and a compact
// offline preview; Enter opens the full entry in a floating terminal,
// Ctrl+C copies the first translation. All lookups are argv arrays run
// through Process (no shell), every answer is bounded and parsed in Logic.js,
// and everything shown is plain text.
Item {
  id: root

  property var shell: null
  property var manifest: null

  // Normally "qamus" from PATH; QAMUS_BIN overrides it (development only).
  // To test a local build, link it as ~/.local/bin/qamus (ahead of /usr/bin).
  readonly property string bin: Quickshell.env("QAMUS_BIN") || "qamus"
  readonly property string pluginId: (manifest && manifest.id) || "io.github.korex-f.qamus"

  property bool opened: false
  property string query: ""

  // "unknown" | "ok" | "missing"
  property string binState: "unknown"

  // Suggestions: state "idle" | "loading" | "ok" | "empty" | "error"
  property string suggestState: "idle"
  property var suggestions: []
  property var suggestError: null
  property int selectedIndex: 0

  // Preview: state "idle" | "loading" | "ok" | "notfound" | "error"
  property string previewState: "idle"
  property var preview: null
  property var previewError: null

  property string toast: ""

  readonly property var selected: selectedIndex >= 0 && selectedIndex < suggestions.length ? suggestions[selectedIndex] : null

  // Shares the [menu] surface tokens, as Emojis does.
  property color background: Commons.Color.menu.background
  property color foreground: Commons.Color.menu.text
  property color border: Commons.Color.menu.border
  property var borderSpec: Border.surfaceSpec("menu", "border", border, Math.max(1, Style.space(2)))
  property color scrim: Commons.Color.menu.scrim
  property color selectedBackground: Commons.Color.menu.selectedBackground
  property color selectedText: Commons.Color.menu.selectedText
  readonly property int cornerRadius: Style.cornerRadius
  property string fontFamily: Style.font.menuFamily
  property int contentMargin: Style.spacing.panelPadding
  property int contentSpacing: Style.spacing.md
  property int headerHeight: Math.max(Style.space(34), Style.font.title + Style.spacing.controlPaddingY * 2)
  property int cardWidth: Math.min(Style.space(680), panel.width - Style.gapsOut * 2)
  // The card is sized to its content: the body is a fixed number of list rows
  // while there are results to show (so it does not jump while typing, and the
  // preview scrolls inside it), and a short strip for hints and messages.
  readonly property int rowHeight: Math.max(Style.space(30), Style.font.title + Style.spacing.controlPaddingY * 2)
  readonly property int listRows: 8
  readonly property int messageRows: 3
  readonly property bool showResults: root.query !== "" && root.binState !== "missing" && root.suggestState !== "error" && root.suggestState !== "empty"
  readonly property int bodyHeight: rowHeight * (showResults ? listRows : messageRows)
  property int cardHeight: Math.min(
    bodyHeight + headerHeight + footer.height + contentSpacing * 3 + 1 + card.contentTopInset + card.contentBottomInset,
    panel.height - Style.gapsOut * 2)
  property int listWidth: Math.round((cardWidth - contentMargin * 2) * 0.36)

  Translations { id: strings; directory: Qt.resolvedUrl("../i18n") }

  // Copy a word anywhere, get a small card under the pointer (see CopyPopup.qml).
  CopyPopup {
    id: copyPopup
    shell: root.shell
    bin: root.bin
    pluginId: root.pluginId
    suspended: root.opened
  }

  property var suggestTracker: Logic.createTracker()
  property var previewTracker: Logic.createTracker()
  property var suggestProc: null
  property var previewProc: null

  function open(payloadJson) {
    var payload = Logic.parsePayload(payloadJson)
    // {"popup": ...} only switches the copy lookup; the overlay stays closed.
    if (payload.popup) {
      copyPopup.command(payload.popup)
      return
    }
    root.opened = true
    root.toast = ""
    root.checkBinary()
    input.text = payload.query
    root.query = payload.query
    root.resetResults()
    if (root.query) root.runSuggest()
    Qt.callLater(function() {
      input.forceActiveFocus()
      input.selectAll()
    })
  }

  function close() {
    root.opened = false
    root.cancelAll()
  }

  function dismiss() {
    root.close()
    if (root.shell && typeof root.shell.hide === "function")
      root.shell.hide(root.pluginId)
  }

  function toggle() {
    if (root.opened) root.dismiss()
    else root.open("{}")
  }

  function cancelAll() {
    suggestDebounce.stop()
    previewDebounce.stop()
    suggestTracker.cancel()
    previewTracker.cancel()
    root.killProc(root.suggestProc)
    root.killProc(root.previewProc)
    root.suggestProc = null
    root.previewProc = null
  }

  function killProc(proc) {
    if (proc && proc.running) proc.running = false
  }

  function resetResults() {
    root.suggestions = []
    root.selectedIndex = 0
    root.suggestState = "idle"
    root.suggestError = null
    root.clearPreview()
  }

  function clearPreview() {
    previewDebounce.stop()
    previewTracker.cancel()
    root.killProc(root.previewProc)
    root.previewProc = null
    root.preview = null
    root.previewError = null
    root.previewState = "idle"
  }

  // The query was edited by the user.
  function queryEdited(text) {
    root.query = Logic.normalizeQuery(text)
    root.toast = ""
    if (!Logic.canLookup(root.query)) {
      suggestDebounce.stop()
      suggestTracker.cancel()
      root.killProc(root.suggestProc)
      root.suggestProc = null
      root.resetResults()
      if (root.query) root.suggestState = "empty"
      return
    }
    root.suggestState = "loading"
    suggestDebounce.restart()
  }

  function runSuggest() {
    if (root.binState === "missing" || !Logic.canLookup(root.query)) return
    var id = suggestTracker.begin()
    root.killProc(root.suggestProc)
    root.suggestState = "loading"
    root.suggestProc = root.spawn("suggest", id, [root.bin, "suggest", root.query, "--limit", "8", "--json"])
  }

  function runPreview() {
    var item = root.selected
    if (!item || root.binState === "missing") return
    var id = previewTracker.begin()
    root.killProc(root.previewProc)
    root.previewState = "loading"
    root.previewProc = root.spawn("preview", id, [root.bin, item.word, "-l", item.lang, "--offline", "--json"])
  }

  function checkBinary() {
    root.spawn("check", 0, ["sh", "-c", 'command -v -- "$1" >/dev/null 2>&1', "sh", root.bin])
  }

  function spawn(kind, id, argv) {
    var proc = procComponent.createObject(root, { kind: kind, reqId: id, command: argv })
    proc.running = true
    return proc
  }

  // A process finished (never a killed or superseded one: the tracker says so).
  function finished(kind, id, code, output) {
    if (kind === "check") {
      root.binState = code === 0 ? "ok" : "missing"
      if (code === 0 && root.opened && root.query && root.suggestState === "idle") root.runSuggest()
      return
    }
    if (kind === "suggest") {
      if (!suggestTracker.isCurrent(id) || !root.opened) return
      var s = Logic.parseSuggestions(output, code)
      root.suggestError = s.error
      root.suggestions = s.suggestions
      root.suggestState = s.state
      root.selectedIndex = 0
      if (s.state === "ok") {
        previewDebounce.restart()
      } else {
        root.clearPreview()
      }
    } else if (kind === "preview") {
      if (!previewTracker.isCurrent(id) || !root.opened) return
      var p = Logic.parsePreview(output, code)
      root.previewError = p.error
      root.preview = p.view
      root.previewState = p.state
    }
  }

  function select(delta) {
    var count = root.suggestions.length
    if (count === 0) return
    root.selectedIndex = Logic.moveIndex(root.selectedIndex, delta, count)
    root.preview = null
    root.previewState = "loading"
    previewDebounce.restart()
    list.positionViewAtIndex(root.selectedIndex, ListView.Contain)
  }

  function openFull() {
    var item = root.selected
    if (!item) return
    var command = Logic.terminalCommand(root.bin, item.word, item.lang)
    if (!command) return
    root.dismiss()
    Util.execArgv(["omarchy-launch-floating-terminal-with-presentation", command])
  }

  function copyTranslation() {
    var word = root.previewState === "ok" ? Logic.firstTranslation(root.preview) : ""
    if (!word) {
      root.toast = strings.t("nothingToCopy")
      return
    }
    Quickshell.execDetached(["wl-copy", "--", word])
    root.toast = strings.t("copied").arg(word)
    toastTimer.restart()
  }

  // Message for the results area, or "" when there is a list to show.
  function errorText(error) {
    if (!error) return ""
    if (error.kind === "no_pack") return strings.t("noPack")
    if (error.kind === "unreadable") return strings.t("unreadable")
    return error.message || strings.t("errorFallback")
  }

  readonly property string statusText: {
    if (root.binState === "missing") return strings.t("missing")
    if (!root.query) return strings.t("hint")
    if (root.suggestState === "error") return root.errorText(root.suggestError)
    if (root.suggestState === "empty") return strings.t("noMatch")
    if (root.suggestState === "loading" && root.suggestions.length === 0) return strings.t("loading")
    return ""
  }

  Timer {
    id: suggestDebounce
    interval: 120
    onTriggered: root.runSuggest()
  }

  Timer {
    id: previewDebounce
    interval: 120
    onTriggered: root.runPreview()
  }

  Timer {
    id: toastTimer
    interval: 700
    onTriggered: root.dismiss()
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

  OverlayWindow {
    id: panel
    shown: root.opened
    WlrLayershell.namespace: "omarchy-qamus"

    Rectangle {
      anchors.fill: parent
      color: root.scrim
    }

    MouseArea {
      anchors.fill: parent
      onClicked: root.dismiss()
    }

    BorderSurface {
      id: card
      width: root.cardWidth
      height: root.cardHeight
      radius: root.cornerRadius
      anchors.centerIn: parent
      color: root.background
      borderSpec: root.borderSpec
      padding: root.contentMargin

      MouseArea { anchors.fill: parent; onClicked: {} }

      Column {
        anchors.fill: parent
        anchors.topMargin: card.contentTopInset
        anchors.rightMargin: card.contentRightInset
        anchors.bottomMargin: card.contentBottomInset
        anchors.leftMargin: card.contentLeftInset
        spacing: root.contentSpacing

        Item {
          width: parent.width
          height: root.headerHeight

          TextInput {
            id: input
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            color: root.foreground
            selectionColor: root.selectedBackground
            selectedTextColor: root.selectedText
            font.family: root.fontFamily
            font.pixelSize: Style.font.heading
            clip: true
            focus: true
            maximumLength: 100
            inputMethodHints: Qt.ImhNoPredictiveText
            onTextEdited: root.queryEdited(text)

            Keys.priority: Keys.BeforeItem
            Keys.onPressed: function(event) {
              var ctrl = (event.modifiers & Qt.ControlModifier) !== 0
              if (event.key === Qt.Key_Escape) {
                root.dismiss()
              } else if (event.key === Qt.Key_Down || (event.key === Qt.Key_Tab && !(event.modifiers & Qt.ShiftModifier)) || (ctrl && event.key === Qt.Key_N)) {
                root.select(1)
              } else if (event.key === Qt.Key_Up || event.key === Qt.Key_Backtab || (event.key === Qt.Key_Tab && (event.modifiers & Qt.ShiftModifier)) || (ctrl && event.key === Qt.Key_P)) {
                root.select(-1)
              } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                root.openFull()
              } else if (ctrl && (event.key === Qt.Key_C || event.key === Qt.Key_Y)) {
                root.copyTranslation()
              } else {
                return
              }
              event.accepted = true
            }

            Text {
              textFormat: Text.PlainText
              anchors.fill: parent
              visible: input.text.length === 0 && input.preeditText.length === 0
              text: strings.t("search")
              color: root.foreground
              opacity: 0.58
              font: input.font
              verticalAlignment: Text.AlignVCenter
              elide: Text.ElideRight
            }
          }
        }

        Rectangle {
          width: parent.width
          height: 1
          color: root.border
          opacity: 0.5
        }

        Item {
          id: body
          width: parent.width
          height: root.bodyHeight

          // Hint / error / empty message, centred over the whole results area.
          Text {
            textFormat: Text.PlainText
            anchors.centerIn: parent
            width: parent.width - 2 * root.contentMargin
            visible: root.statusText !== ""
            text: root.statusText
            color: root.foreground
            opacity: 0.7
            wrapMode: Text.Wrap
            maximumLineCount: 4
            elide: Text.ElideRight
            horizontalAlignment: Text.AlignHCenter
            font.family: root.fontFamily
            font.pixelSize: Style.font.title
          }

          Row {
            anchors.fill: parent
            spacing: root.contentSpacing
            visible: root.statusText === ""

            ListView {
              id: list
              width: root.listWidth
              height: parent.height
              clip: true
              model: root.suggestions
              boundsBehavior: Flickable.StopAtBounds

              delegate: Rectangle {
                required property int index
                required property var modelData
                readonly property bool current: index === root.selectedIndex

                width: list.width
                height: root.rowHeight
                radius: root.cornerRadius
                color: current ? root.selectedBackground : "transparent"

                Text {
                  textFormat: Text.PlainText
                  anchors.left: parent.left
                  anchors.leftMargin: Style.space(8)
                  anchors.right: tag.left
                  anchors.rightMargin: Style.space(6)
                  anchors.verticalCenter: parent.verticalCenter
                  text: parent.modelData.word
                  color: parent.current ? root.selectedText : root.foreground
                  font.family: root.fontFamily
                  font.pixelSize: Style.font.title
                  elide: Text.ElideRight
                }
                Text {
                  id: tag
                  textFormat: Text.PlainText
                  anchors.right: parent.right
                  anchors.rightMargin: Style.space(8)
                  anchors.verticalCenter: parent.verticalCenter
                  text: strings.t("lang." + parent.modelData.lang, parent.modelData.lang.toUpperCase())
                  color: parent.current ? root.selectedText : root.foreground
                  opacity: 0.6
                  font.family: root.fontFamily
                  font.pixelSize: Style.font.caption
                }

                MouseArea {
                  anchors.fill: parent
                  onClicked: {
                    root.selectedIndex = index
                    root.runPreview()
                    input.forceActiveFocus()
                  }
                  onDoubleClicked: {
                    root.selectedIndex = index
                    root.openFull()
                  }
                }
              }
            }

            Item {
              width: parent.width - root.listWidth - root.contentSpacing
              height: parent.height
              clip: true

              Text {
                textFormat: Text.PlainText
                anchors.centerIn: parent
                visible: root.previewState === "notfound" || root.previewState === "loading" || root.previewState === "error"
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                maximumLineCount: 4
                elide: Text.ElideRight
                color: root.foreground
                opacity: 0.6
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
                text: root.previewState === "loading" ? strings.t("previewLoading")
                  : root.previewState === "notfound" ? strings.t("previewNotFound")
                  : root.errorText(root.previewError)
              }

              Flickable {
                id: previewArea
                anchors.fill: parent
                visible: root.previewState === "ok" && root.preview !== null
                contentWidth: width
                contentHeight: previewColumn.height
                boundsBehavior: Flickable.StopAtBounds

              Column {
                id: previewColumn
                width: previewArea.width
                spacing: Style.space(6)

                Text {
                  textFormat: Text.PlainText
                  width: parent.width
                  text: root.preview ? root.preview.headword : ""
                  color: root.foreground
                  font.family: root.fontFamily
                  font.pixelSize: Style.font.heading
                  font.bold: true
                  elide: Text.ElideRight
                }
                Text {
                  textFormat: Text.PlainText
                  width: parent.width
                  visible: text !== ""
                  text: root.preview ? root.preview.ipa : ""
                  color: root.foreground
                  opacity: 0.6
                  font.family: root.fontFamily
                  font.pixelSize: Style.font.bodySmall
                  elide: Text.ElideRight
                }

                Repeater {
                  model: root.preview ? root.preview.translations : []
                  delegate: Column {
                    required property var modelData
                    width: parent.width
                    spacing: 0

                    Text {
                      textFormat: Text.PlainText
                      width: parent.width
                      text: parent.modelData.pos + (parent.modelData.indicator ? "  (" + parent.modelData.indicator + ")" : "")
                      color: root.foreground
                      opacity: 0.55
                      font.family: root.fontFamily
                      font.pixelSize: Style.font.bodySmall
                      elide: Text.ElideRight
                    }
                    Flow {
                      width: parent.width
                      spacing: Style.space(6)
                      Repeater {
                        model: parent.parent.modelData.items
                        delegate: Row {
                          required property var modelData
                          spacing: Style.space(3)
                          Text {
                            textFormat: Text.PlainText
                            text: parent.modelData.word
                            color: root.foreground
                            font.family: root.fontFamily
                            font.pixelSize: Style.font.title
                            font.bold: true
                          }
                          Text {
                            textFormat: Text.PlainText
                            visible: parent.modelData.gender !== ""
                            text: parent.modelData.gender
                            color: root.foreground
                            opacity: 0.55
                            font.family: root.fontFamily
                            font.pixelSize: Style.font.bodySmall
                            font.italic: true
                          }
                        }
                      }
                    }
                  }
                }

                Repeater {
                  model: root.preview ? root.preview.definitions : []
                  delegate: Text {
                    required property var modelData
                    textFormat: Text.PlainText
                    width: parent.width
                    text: modelData.gloss
                    color: root.foreground
                    opacity: 0.8
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                    font.family: root.fontFamily
                    font.pixelSize: Style.font.body
                  }
                }

                Text {
                  textFormat: Text.PlainText
                  width: parent.width
                  visible: root.preview !== null && root.preview.synonyms.length > 0
                  text: root.preview && root.preview.synonyms.length > 0 ? strings.t("synonyms") + ": " + root.preview.synonyms.join(", ") : ""
                  color: root.foreground
                  opacity: 0.6
                  wrapMode: Text.Wrap
                  maximumLineCount: 2
                  elide: Text.ElideRight
                  font.family: root.fontFamily
                  font.pixelSize: Style.font.bodySmall
                }
              }
              }
            }
          }
        }

        Text {
          id: footer
          textFormat: Text.PlainText
          width: parent.width
          text: root.toast !== "" ? root.toast
            : strings.t("footer.open") + "   " + strings.t("footer.copy") + "   " + strings.t("footer.close")
          color: root.foreground
          opacity: root.toast !== "" ? 0.9 : 0.5
          font.family: root.fontFamily
          font.pixelSize: Style.font.bodySmall
          elide: Text.ElideRight
        }
      }
    }
  }
}
