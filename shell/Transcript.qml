pragma ComponentBehavior: Bound
// qmllint disable missing-property
// ^ qs.Commons / qs.Ui expose nested QtObjects (Style.spacing, Color.popups) the linter cannot type
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.Commons
import qs.Commons as Commons

// Conversation top: the transcript toggle and, below it, the transcript with archived
// answers in one virtualized list (capped at 500 rows by Client). The parent anchors
// it to the top and sets `height` to the y of the card below it.
Item {
    id: root

    required property var daemon
    required property var theme
    required property var themedLinks
    required property bool open
    signal toggled()

    readonly property real barHeight: tbar.height + (hint.visible ? hint.height + Style.spacing.md : 0)   // the toggle, and the hint while there is nothing to list
    readonly property string iDown: String.fromCodePoint(0xf0140)
    readonly property string iRight: String.fromCodePoint(0xf0142)

    Row {   // transcript toggle
        id: tbar
        anchors.top: parent.top
        IconButton { ts: root.theme.ts; iconText: root.open ? root.iDown : root.iRight; text: "Transcript"; tooltipText: root.open ? "Collapse the transcript" : "Expand the transcript"; onClicked: root.toggled() }
    }

    UiText {   // nothing yet: one line under the toggle, and NOW moves up to it
        id: hint
        visible: root.open && root.daemon.transcript.count === 0
        anchors { left: parent.left; right: parent.right; top: tbar.bottom; topMargin: Style.spacing.xs }
        textFormat: Text.PlainText
        text: root.daemon.recording ? "Listening for speech\u2026" : "Press record to start"
        color: Commons.Color.popups.text
        opacity: root.theme.dim
        font.italic: true
        font.pixelSize: root.theme.bodySmall
    }

    // Scrolls to a line (Client.lineRequested) and outlines it for 2 s; no animation, so reduceMotion needs nothing.
    function jumpTo(id) {
        var m = root.daemon.transcript;
        for (var i = 0; i < m.count; i++) {
            if (m.get(i).lineId !== id) continue;
            var at = i;
            if (!root.open) root.toggled();
            tlist.follow = false;
            m.setProperty(at, "flash", true);
            flashTimer.restart();
            Qt.callLater(function() { tlist.positionViewAtIndex(at, ListView.Center); });
            return;
        }
    }
    Connections { target: root.daemon; function onLineRequested(id) { root.jumpTo(id); } }
    Timer {
        id: flashTimer
        interval: 2000
        onTriggered: { var m = root.daemon.transcript; for (var i = 0; i < m.count; i++) if (m.get(i).flash) m.setProperty(i, "flash", false); }
    }

    Item {
        visible: root.open
        anchors { top: tbar.bottom; left: parent.left; right: parent.right; bottom: parent.bottom; bottomMargin: Style.spacing.md }
        IconButton {   // the rows are a window around a searched line; live lines are only counted
            id: backBtn
            objectName: "backToLatest"
            ts: root.theme.ts
            visible: root.daemon.viewingPast
            anchors { bottom: tlist.top; bottomMargin: Style.spacing.xs; left: parent.left }
            text: "Back to latest (" + root.daemon.pastNew + " new)"
            bordered: true
            tooltipText: "Return to the live transcript"
            onClicked: { tlist.follow = true; root.daemon.backToLatest(); }
        }
        ListView {
            id: tlist
            anchors { bottom: parent.bottom; left: parent.left; right: parent.right }
            // contentHeight is estimated from the delegates in view, which depend on height: read it one tick late
            property real fitH: 0
            height: Math.min(fitH, parent.height - (backBtn.visible ? backBtn.height + Style.spacing.xs : 0))
            clip: true
            spacing: root.theme.section
            model: root.daemon.transcript
            property bool follow: true
            // Exact bottom; positionViewAtEnd works from estimated delegate heights.
            function toEnd() { if (follow) contentY = originY + Math.max(0, contentHeight - height); }
            onContentHeightChanged: Qt.callLater(function() { fitH = contentHeight; toEnd(); })
            onHeightChanged: Qt.callLater(toEnd)   // the NOW panel grows and shrinks the list
            onMovementEnded: follow = atYEnd
            delegate: Item {
                id: row
                required property string who
                required property string speaker
                required property string body
                required property bool partial
                required property real t0
                required property string lineId
                required property string speakerKey
                required property string sources
                required property int citeMax
                required property int citeNotes
                required property bool changedAfter
                required property bool edited
                required property string heard
                required property bool bookmarked
                required property bool shortened
                required property bool flash
                property bool expanded: false
                property bool editing: false
                property bool correcting: false   // the Correct field is open
                property bool more: false         // the row's actions are shown
                readonly property bool actionable: lineId !== "" && !partial && !answer
                readonly property bool renamable: who === "system" && speakerKey !== "" && !partial
                readonly property bool answer: who === "answer"
                readonly property bool mine: who === "mic" || who === "asked"
                readonly property bool bubble: who === "mic" || who === "system" || who === "room" || who === "asked"
                readonly property string label: who === "asked" ? "You · Asked" : who === "mic" ? "You · Spoke" : who === "room" ? "Room" : (speaker !== "" ? speaker : "Them")
                readonly property string stamp: !partial && t0 >= 0 && who !== "asked" ? " \u00b7 " + root.daemon.fmtTime(t0) : ""
                readonly property string shown: root.daemon.stripCites(body, citeMax, citeNotes)
                width: ListView.view.width
                height: answer ? card2.height : bubble ? bub.height : err.implicitHeight
                // Markdown and line height settle after layout; keep the end pinned while following.
                onHeightChanged: Qt.callLater(tlist.toEnd)
                Rectangle {   // flat, borderless bubble
                    id: bub
                    visible: row.bubble
                    x: row.mine ? row.width - width : 0
                    width: Math.min(row.width * 0.8, Math.max(btxt.implicitWidth, hdr.implicitWidth, row.more ? acts.implicitWidth : 0, row.editing || row.correcting ? Style.space(160) * root.theme.ts : 0) + root.theme.padX * 1.5)
                    height: bcol.implicitHeight + root.theme.padY * 1.5
                    radius: root.theme.radius
                    border.width: row.flash ? 2 : 0
                    border.color: Commons.Color.accent
                    color: row.mine ? Qt.alpha(Commons.Color.accent, 0.14) : Qt.alpha(Commons.Color.foreground, 0.06)
                    Column {
                        id: bcol
                        x: root.theme.padX * 0.75; y: root.theme.padY * 0.75
                        width: parent.width - root.theme.padX * 1.5
                        spacing: Style.space(3)
                        Row {
                            id: hdr
                            visible: !row.editing
                            spacing: Style.spacing.xs
                            UiText {
                                id: blabel
                                objectName: "bubbleLabel"
                                anchors.verticalCenter: parent.verticalCenter
                                textFormat: Text.PlainText
                                text: row.label + row.stamp
                                color: Commons.Color.popups.text
                                opacity: root.theme.dim
                                font.pixelSize: root.theme.caption
                                font.bold: true
                                font.underline: row.renamable && lmouse.containsMouse
                                Accessible.role: row.renamable ? Accessible.Button : Accessible.StaticText
                                Accessible.name: row.renamable ? "Rename " + row.label : text
                                Accessible.onPressAction: { if (row.renamable) row.editing = true; }
                                MouseArea {
                                    id: lmouse
                                    objectName: "renameLabel"
                                    anchors.fill: parent
                                    enabled: row.renamable
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: { row.more = false; row.editing = true; }
                                    ToolTip.visible: containsMouse && row.speakerKey === "them"
                                    ToolTip.text: "All remote speakers (this engine does not tell them apart)"
                                }
                            }
                            UiText {
                                objectName: "bookmarkStar"
                                visible: row.bookmarked
                                anchors.verticalCenter: parent.verticalCenter
                                textFormat: Text.PlainText
                                text: "\u2605"
                                color: Commons.Color.accent
                                font.pixelSize: root.theme.caption
                                Accessible.role: Accessible.StaticText
                                Accessible.name: "Bookmarked"
                            }
                            UiText {
                                objectName: "editedMark"
                                visible: row.edited
                                anchors.verticalCenter: parent.verticalCenter
                                textFormat: Text.PlainText
                                text: "edited"
                                color: Commons.Color.popups.text
                                opacity: root.theme.dim
                                font.italic: true
                                font.pixelSize: root.theme.caption
                                Accessible.role: Accessible.StaticText
                                Accessible.name: row.heard !== "" ? "Edited, heard: " + row.heard : "Edited"
                                MouseArea {
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    ToolTip.visible: containsMouse && row.heard !== ""
                                    ToolTip.text: "Heard: " + row.heard
                                }
                            }
                            IconButton {
                                objectName: "rowMore"
                                visible: row.actionable
                                anchors.verticalCenter: parent.verticalCenter
                                ts: root.theme.ts
                                text: "\u22ef"
                                Accessible.name: "more"
                                tooltipText: "Correct, bookmark or ask about this line"
                                onClicked: { row.more = !row.more; row.correcting = false; }
                            }
                        }
                        Input {
                            id: renameInput
                            objectName: "renameInput"
                            ts: root.theme.ts
                            visible: row.editing
                            width: parent.width
                            accessibleName: "Speaker name"
                            maximumLength: 60
                            onVisibleChanged: { if (visible) { text = row.speaker; forceActiveFocus(); selectAll(); } }
                            onAccepted: { root.daemon.send("speakers.rename", { key: row.speakerKey, name: text.trim() }); row.editing = false; }
                            onActiveFocusChanged: { if (!activeFocus) row.editing = false; }
                            Keys.onEscapePressed: function(e) { row.editing = false; e.accepted = true; }
                        }
                        Input {
                            id: correctInput
                            objectName: "correctInput"
                            ts: root.theme.ts
                            visible: row.correcting
                            width: parent.width
                            accessibleName: "Correct this line"
                            maximumLength: 32000
                            onVisibleChanged: { if (visible) { text = row.body; forceActiveFocus(); selectAll(); } }
                            onAccepted: {
                                var t = text.trim();
                                if (t !== "" && t !== row.body) root.daemon.send("transcript.edit", { id: row.lineId, text: t });
                                row.correcting = false; row.more = false;
                            }
                            onActiveFocusChanged: { if (!activeFocus) row.correcting = false; }
                            Keys.onEscapePressed: function(e) { row.correcting = false; e.accepted = true; }
                        }
                        Row {
                            id: acts
                            visible: row.more && row.actionable && !row.correcting
                            spacing: Style.spacing.xs
                            IconButton {
                                id: copyLine
                                objectName: "copyLine"
                                property bool copied: false
                                ts: root.theme.ts
                                text: copied ? "Copied" : "Copy"
                                tooltipText: "Copy this line"
                                function done(t) { root.daemon.copy(t); copied = true; copiedLine.restart(); }
                                // A shortened row shows a preview: copy the saved line instead.
                                onClicked: {
                                    if (!row.shortened) { done(row.body); return; }
                                    root.daemon.send("transcript.get", { around: row.lineId, limit: 1 }, function(r) {
                                        var l = r.ok && r.data ? (r.data.lines || []).find(function(x) { return x.id === row.lineId; }) : null;
                                        if (l) copyLine.done(String(l.text));
                                    });
                                }
                                Timer { id: copiedLine; interval: 1500; onTriggered: { copyLine.copied = false; row.more = false; } }
                            }
                            IconButton { objectName: "correctLine"; ts: root.theme.ts; visible: !row.shortened; text: "Correct"; tooltipText: "Fix what was heard"; onClicked: row.correcting = true }
                            IconButton { objectName: "bookmarkLine"; ts: root.theme.ts; text: "Bookmark"; tooltipText: row.bookmarked ? "Remove the bookmark" : "Mark this moment"; onClicked: { root.daemon.send("bookmark.set", { line: row.lineId, on: !row.bookmarked }); row.more = false; } }
                            IconButton { objectName: "askLine"; ts: root.theme.ts; text: "Ask"; tooltipText: "Ask about this line"; onClicked: { root.daemon.quote = { line: row.lineId, label: (row.speaker !== "" ? row.speaker : row.label) + " \u00b7 " + root.daemon.fmtTime(row.t0) + " \u00b7 " + row.body.slice(0, 80) }; row.more = false; } }
                        }
                        UiText {
                            id: btxt
                            visible: !row.correcting
                            width: parent.width
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            text: row.body
                            color: Commons.Color.popups.text
                            font.italic: row.partial
                            font.pixelSize: root.theme.bodySmall
                            lineHeight: root.theme.leading
                        }
                    }
                }
                Rectangle {   // an earlier answer: accent stripe, label, markdown
                    id: card2
                    visible: row.answer
                    width: parent.width
                    height: ansCol.implicitHeight + root.theme.padY * 1.5
                    radius: root.theme.radius
                    border.width: row.flash ? 2 : 0
                    border.color: Commons.Color.accent
                    color: Qt.alpha(Commons.Color.accent, 0.08)
                    Rectangle { width: Style.space(4); height: parent.height - root.theme.radius; anchors.verticalCenter: parent.verticalCenter; x: Style.spacing.xs; radius: width / 2; color: Commons.Color.accent }
                    Column {
                        id: ansCol
                        x: root.theme.padX; y: root.theme.padY * 0.75
                        width: parent.width - root.theme.padX * 2
                        spacing: Style.space(4)
                        RowLayout {
                            width: parent.width
                            UiText { Layout.fillWidth: true; textFormat: Text.PlainText; text: "Suggested answer"; color: Commons.Color.popups.text; opacity: root.theme.dim; font.pixelSize: root.theme.caption; font.bold: true; }
                            IconButton { objectName: "answerToggle"; ts: root.theme.ts; visible: row.expanded || ansText.truncated; text: row.expanded ? "Hide" : "Show"; tooltipText: row.expanded ? "Collapse the answer" : "Show the whole answer"; onClicked: row.expanded = !row.expanded }
                        }
                        UiText {
                            id: ansText
                            width: parent.width
                            // earlier answers fold to two plain lines; Show brings the Markdown back
                            textFormat: row.expanded ? Text.MarkdownText : Text.PlainText
                            wrapMode: Text.Wrap
                            maximumLineCount: row.expanded ? 100000 : 2
                            mayCut: !row.expanded   // folded to two lines; Show opens it
                            elide: row.expanded ? Text.ElideNone : Text.ElideRight
                            text: row.expanded ? root.themedLinks(row.shown) : String(row.shown).replace(/\*+|__|`/g, "").replace(/^#+\s*/gm, "").replace(/^\s*[-*]\s+/gm, "\u2022 ").replace(/\s*\n+\s*/g, "  ")
                            color: Commons.Color.popups.text
                            linkColor: Commons.Color.accent
                            font.pixelSize: root.theme.bodySmall
                            lineHeight: root.theme.leading
                            onLinkActivated: function(link) { Qt.openUrlExternally(link); }
                        }
                        Sources {
                            objectName: "answerSources"
                            width: parent.width
                            daemon: root.daemon
                            theme: root.theme
                            sources: row.sources
                            citeMax: row.citeMax
                            citeNotes: row.citeNotes
                        }
                        UiText {
                            objectName: "namesChanged"
                            visible: row.changedAfter
                            width: parent.width
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            text: "Names or lines changed after this answer"
                            color: Commons.Color.popups.text
                            opacity: root.theme.dim
                            font.italic: true
                            font.pixelSize: root.theme.caption
                        }
                    }
                }
                UiText {
                    id: err
                    visible: !row.answer && !row.bubble
                    width: parent.width
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    text: row.who === "error" ? "Error: " + row.body : row.body
                    color: Commons.Color.popups.text
                    opacity: row.who === "notice" ? root.theme.dim : 1
                    font.italic: row.who === "notice"
                    font.pixelSize: (row.who === "notice" ? Style.font.caption : Style.font.bodySmall) * root.theme.ts
                }
            }
        }
    }
}
