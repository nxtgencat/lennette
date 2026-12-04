pragma ComponentBehavior: Bound
// qmllint disable missing-property
// ^ qs.Commons / qs.Ui expose nested QtObjects (Style.spacing, Color.popups) the linter cannot type
import QtQuick
import Quickshell
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Meeting AI bar indicator: a dot and timer while recording (dim dot = maybe a call, outlined dot =
// a call nobody is recording, with a "Take notes?" chip). Click opens a small menu
// (Start/Stop, Pause, Open, Meetings, New, Quit); quitting asks for confirmation.
BarWidget {
    id: root
    moduleName: "nixarchy.meetingai"

    property double now: Date.now()
    property bool menuOpen: false
    property bool confirmQuit: false

    readonly property string timer: {
        if (!client.recording || !client.state.since) return "";
        var end = client.state.paused === true && client.state.paused_at ? client.state.paused_at : root.now;   // frozen while paused
        var s = Math.max(0, Math.floor((end - client.state.since - (Number(client.state.paused_ms) || 0)) / 1000));
        var m = Math.floor(s / 60);
        return m + ":" + (s % 60 < 10 ? "0" : "") + (s % 60);
    }

    implicitWidth: row.implicitWidth
    implicitHeight: button.implicitHeight

    Client { id: client }
    readonly property var calls: client.calls
    property double handoffGen: 0
    property bool stateSeen: false
    readonly property bool busy: client.recording || root.finishing
    readonly property bool offering: client.connected && calls.call === "call" && !root.busy && client.state.handoff_pending !== true && CallOffer.dismissed !== (calls.since || 1)

    Connections {
        target: client
        function onAnswerDone() { if (!BarState.overlayOpen) BarState.answerUnseen = true; }
        function onStateChanged() {
            var h = client.state.handoff;
            if (!root.stateSeen) {
                root.stateSeen = true;
                if (typeof h === "number") root.handoffGen = h;
                return;
            }
            if (typeof h === "number" && h !== root.handoffGen) {
                root.handoffGen = h;
                CallOffer.dismissed = -1;
            }
        }
    }
    readonly property string callGlyph: {
        var a = calls.app.toLowerCase();
        return a.indexOf("discord") >= 0 || a.indexOf("vesktop") >= 0 ? "\u{F066F}" : a.indexOf("slack") >= 0 ? "\u{F04B1}" : a.indexOf("skype") >= 0 ? "\u{F036F}" : "\u{F0567}";
    }
    readonly property string callTip: (calls.call === "maybe" ? "Possible call" : "Call") + (calls.app ? " · " + calls.app : "") + (calls.title ? " · " + calls.title : "")

    readonly property var stopping: client.recording ? (client.state.stopping || null) : null
    readonly property var inactive: client.recording ? (client.state.inactivity_chip || null) : null
    property double stopAt: 0   // when the countdown ends, from in_s at the last state
    onStoppingChanged: { root.now = Date.now(); root.stopAt = root.stopping ? root.now + Number(root.stopping.in_s) * 1000 : 0; }   // same clock, or a mid-second event reads in_s + 1
    readonly property int stopLeft: root.stopping ? Math.max(0, Math.ceil((root.stopAt - root.now) / 1000)) : 0
    readonly property string windowTip: {
        var w = client.state.call_window || {};
        return w.state === "bound" ? "Meeting window" + (calls.app ? " \u00b7 " + calls.app : "") + (w.class ? " \u00b7 " + w.class : "") : w.state === "ambiguous" ? "several possible windows" : "no meeting window";
    }

    function takeNotes() {
        client.send("record.start", calls.title ? { new: true, title: calls.title } : { new: true }, function(r) {
            var e = String(r.error || "");
            if (r.ok) return;
            if (e.indexOf("consent_required") === 0) root.run("omarchy-shell meetingai show");   // the consent banner is in the overlay
            else Quickshell.execDetached(["notify-send", "-a", "nixarchy-meetingai", "nixarchy-meetingai", e.replace(/^local_only: /, "")]);
        });
    }
    Rec { id: rec; background: Commons.Color.bar.background }
    readonly property bool finishing: !client.recording && client.state.finishing === true
    property real pulse: 1
    readonly property bool pulsing: client.recording && !Style.reduceMotion && !client.reduceMotion
    SequentialAnimation on pulse {
        loops: Animation.Infinite
        running: root.pulsing
        NumberAnimation { to: 0.6; duration: 900; easing.type: Easing.InOutSine }
        NumberAnimation { to: 1; duration: 900; easing.type: Easing.InOutSine }
    }

    Timer {
        interval: 1000; repeat: true; running: client.recording
        onTriggered: root.now = Date.now()
    }

    function close() { root.menuOpen = false; root.confirmQuit = false; }

    function run(cmd) { if (root.bar) root.bar.run(cmd); }

    function choose(cmd) {
        root.menuOpen = false;
        root.confirmQuit = false;
        if (cmd === "open") root.run("omarchy-shell meetingai toggle");
        else if (cmd === "meetings") root.run("omarchy-shell meetingai meetings");
        else if (cmd === "record.stop") client.send(cmd, { reason: "bar" });
        else if (cmd === "record.pause") client.send(cmd, { on: client.state.paused !== true });
        else client.send(cmd, {});
    }

    // The menu per state: Start / Stop and Pause only make sense one way round; New only when idle.
    readonly property var menuModel: {
        var m = client.recording
            ? [{ label: "Stop recording", cmd: "record.stop" }, { label: client.state.paused === true ? "Resume" : "Pause", cmd: "record.pause" }]
            : [{ label: "Start recording", cmd: "record.start" }];
        m.push({ label: "Open Meeting AI", cmd: "open" }, { label: "Meetings", cmd: "meetings" });
        if (!client.recording) m.push({ label: "New", cmd: "session.new" });
        m.push({ label: "Quit Meeting AI\u2026", cmd: "ask-quit" });
        return m;
    }

    // At most one small status chip, never beside an action chip. Priority: Paused, Mic/Sys off, Answer ready, Cloud.
    readonly property bool actionChip: root.stopping !== null || root.inactive !== null || root.offering
    readonly property string statusText: {
        if (root.actionChip) return "";
        var st = client.state;
        if (client.recording && st.paused === true) return "Paused";
        if (client.recording && (st.mic === false || st.system === false)) return st.mic === false && st.system === false ? "Mic + Sys off" : st.mic === false ? "Mic off" : "Sys off";
        if (BarState.answerUnseen) return "Answer ready";
        if (client.recording && st.cloud === true) return "Cloud";
        return "";
    }

    Row {
        id: row
        height: parent.height
        spacing: Style.spacing.xs

        BarIconButton {
            id: button
            bar: root.bar
            text: "\u{F0C46}"   // nf-md-calendar_text_outline: meeting notes (the microphone_message glyph read as a bug at bar size)
            active: client.recording
            dimmed: !client.connected
            tooltipText: !client.connected ? "Meeting AI: daemon not running" : (client.recording ? "Taking notes · " + root.timer + " · " + root.windowTip : root.finishing ? "Meeting AI: finishing the recording" : calls.call !== "none" ? root.callTip : "Meeting AI")
            onPressed: function(b) {
                if (b === Qt.RightButton) root.run("omarchy-shell meetingai toggle");
                else { root.menuOpen = !root.menuOpen; root.confirmQuit = false; }
            }
        }

        Rectangle {   // filled red and pulsing while recording (steady while finishing); outlined = a call; dim = maybe
            id: dot
            visible: root.busy || calls.call !== "none"
            width: Style.space(11); height: width; radius: width / 2
            anchors.verticalCenter: parent.verticalCenter
            color: root.busy ? rec.red : calls.call === "maybe" ? Commons.Color.bar.text : "transparent"
            border.width: !root.busy && calls.call === "call" ? Math.max(1, Math.round(Style.space(2))) : 0
            border.color: rec.red
            opacity: root.pulsing ? root.pulse : (!root.busy && calls.call === "maybe" ? 0.35 : 1)
        }
        Text {
            visible: client.recording
            textFormat: Text.PlainText
            anchors.verticalCenter: parent.verticalCenter
            text: root.timer
            color: Commons.Color.bar.text
            font.bold: true
            font.family: Style.font.family
            font.pixelSize: Style.font.caption
        }
        Rectangle {   // paused, a source off, an unseen answer, or cloud processing: one at a time
            objectName: "statusChip"
            visible: root.statusText !== ""
            anchors.verticalCenter: parent.verticalCenter
            width: statusLabel.implicitWidth + Style.spacing.sm * 2
            height: statusLabel.implicitHeight + Style.spacing.xs * 2
            radius: height / 2
            color: "transparent"
            border.width: 1
            border.color: Commons.Color.bar.text
            Accessible.role: Accessible.StaticText
            Accessible.name: root.statusText
            Text {
                id: statusLabel
                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: root.statusText
                color: Commons.Color.bar.text
                font.family: Style.font.family
                font.pixelSize: Style.font.caption
            }
        }
        Rectangle {   // the daemon is about to stop the notes: click keeps them
            objectName: "stopChip"
            visible: root.stopping !== null
            anchors.verticalCenter: parent.verticalCenter
            width: stopText.implicitWidth + Style.spacing.sm * 2
            height: stopText.implicitHeight + Style.spacing.xs * 2
            radius: height / 2
            color: "transparent"
            border.width: 1
            border.color: Commons.Color.bar.text
            Accessible.role: Accessible.Button
            Accessible.name: "Keep recording"
            Text {
                id: stopText
                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: "Notes stop in " + root.stopLeft + " s \u00b7 Keep"
                color: Commons.Color.bar.text
                font.family: Style.font.family
                font.pixelSize: Style.font.caption
            }
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: client.send("record.keep", { gen: root.stopping.gen })
            }
        }
        Rectangle {   // no sound for a while: click stops the notes
            objectName: "inactivityChip"
            visible: root.inactive !== null && root.stopping === null
            anchors.verticalCenter: parent.verticalCenter
            width: inactText.implicitWidth + Style.spacing.sm * 2
            height: inactText.implicitHeight + Style.spacing.xs * 2
            radius: height / 2
            color: "transparent"
            border.width: 1
            border.color: Commons.Color.bar.text
            Accessible.role: Accessible.Button
            Accessible.name: "Stop notes"
            Text {
                id: inactText
                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: root.inactive ? "No sound for " + root.inactive.minutes + " min \u00b7 Stop notes" : ""
                color: Commons.Color.bar.text
                font.family: Style.font.family
                font.pixelSize: Style.font.caption
            }
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: client.send("record.stop", { reason: "inactivity_chip" })
            }
        }
        Rectangle {   // click starts the notes, right-click dismisses it for this call
            id: chip
            objectName: "takeNotesChip"
            visible: root.offering
            anchors.verticalCenter: parent.verticalCenter
            width: chipRow.implicitWidth + Style.spacing.sm * 2
            height: chipRow.implicitHeight + Style.spacing.xs * 2
            radius: height / 2
            color: "transparent"
            border.width: 1
            border.color: Commons.Color.bar.text
            Accessible.role: Accessible.Button
            Accessible.name: "Take notes"
            Row {
                id: chipRow
                anchors.centerIn: parent
                spacing: Style.spacing.xs
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: root.callGlyph
                    color: Commons.Color.bar.text
                    font.family: Style.font.family
                    font.pixelSize: Style.font.caption
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "Take notes?"
                    color: Commons.Color.bar.text
                    font.family: Style.font.family
                    font.pixelSize: Style.font.caption
                }
            }
            MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.LeftButton | Qt.RightButton
                cursorShape: Qt.PointingHandCursor
                onClicked: function(m) {
                    if (m.button === Qt.RightButton) CallOffer.dismissed = calls.since || 1;
                    else root.takeNotes();
                }
            }
        }
    }

    PopupCard {
        id: popup
        anchorItem: root
        bar: root.bar
        owner: root
        open: root.menuOpen
        // The stop confirmation needs a wide card: ConfirmDialog takes the host's width less 32 (306 here); at the menu's 180 its text wrapped one word per line.
        // shortcut: the height is a constant (fits 5 lines; scales with the font size), a pinned larger `title` font token alone can clip it; upgrade by giving ConfirmDialog an implicitHeight in the Omarchy tree.
        contentWidth: popup.fittedContentWidth(Style.space(root.confirmQuit ? 370 : 180))
        contentHeight: popup.fittedContentHeight(root.confirmQuit ? Style.space(190) : col.implicitHeight)

        Column {
            id: col
            visible: !root.confirmQuit   // the menu labels showed faintly through the dialog's scrim
            width: parent.width
            spacing: Style.spacing.xs

            Repeater {
                model: root.menuModel
                Button {
                    required property var modelData
                    width: col.width
                    leftAlign: true
                    text: modelData.label
                    onClicked: {
                        if (modelData.cmd === "ask-quit") root.confirmQuit = true;
                        else root.choose(modelData.cmd);
                    }
                }
            }
        }

        ConfirmDialog {
            anchors.fill: parent
            opened: root.confirmQuit
            z: 10
            message: client.recording ? "Quit Meeting AI? The recording in progress is finished first and its notes are written." : "Quit Meeting AI? The daemon exits; nothing is recorded until it starts again."
            confirmText: "Quit"
            background: Commons.Color.popups.background
            onCanceled: { root.confirmQuit = false; root.menuOpen = false; }
            onConfirmed: root.choose("quit")
        }
    }
}
