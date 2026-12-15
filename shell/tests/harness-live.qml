import QtQuick
import Quickshell
import Quickshell.Wayland
import qs.Commons as Commons
import "geometry.js" as Geo

// Overlay plus bar pill for tests/live-shots.sh, against fake-daemon.py --live.
ShellRoot {
    id: root
    readonly property string scenario: Quickshell.env("SCENARIO")
    readonly property bool customScenario: root.scenario === "voice-command" || root.scenario === "watch-alert" || root.scenario === "speakers" || root.scenario === "show-prompt" || root.scenario === "fallback-toast"
    property var snap: ({})
    property string lastWin: ""
    property int linesBefore: -1
    function find(it, name, depth) {
        if (!it || !it.visible || (depth || 0) > 60) return null;
        if (it.objectName === name) return it;
        var kids = it.children || [];
        for (var i = 0; i < kids.length; i++) { var f = find(kids[i], name, (depth || 0) + 1); if (f) return f; }
        return null;
    }
    function texts(it, depth) {
        if (!it || !it.visible || (depth || 0) > 60) return "";
        var s = typeof it.text === "string" ? it.text : "", kids = it.children || [];
        for (var i = 0; i < kids.length; i++) { var t = texts(kids[i], (depth || 0) + 1); if (t) s = s ? s + " " + t : t; }
        return s;
    }
    function click(it) {
        if (!it) return;
        if (typeof it.clicked === "function") { it.clicked(); return; }
        var kids = it.children || [];
        for (var i = 0; i < kids.length; i++) if (typeof kids[i].clicked === "function") { kids[i].clicked(null); return; }
    }
    function barTip(it, depth) {
        if (!it || (depth || 0) > 20) return "";
        if (typeof it.tooltipText === "string" && it.tooltipText !== "") return it.tooltipText;
        var kids = it.children || [];
        for (var i = 0; i < kids.length; i++) { var t = barTip(kids[i], (depth || 0) + 1); if (t) return t; }
        return "";
    }
    Overlay {
        id: overlay
        Component.onCompleted: overlay.open("{}")
    }
    Timer { interval: 19500; running: overlay.iv; onTriggered: overlay.candidateHook("new") }   // interviewer: inline rows, then the delete dialog
    Timer { interval: 21500; running: overlay.iv; onTriggered: overlay.candidateHook("attach") }
    Timer { interval: 23500; running: overlay.iv; onTriggered: overlay.candidateHook("delete") }
    Timer { interval: 13000; running: Quickshell.env("MEETINGAI_ASK") === "1"; onTriggered: overlay.submit("What should I say?", []) }   // SCENARIO=error: a question that fails
    Timer { interval: 19000; running: !overlay.iv && Quickshell.env("MEETINGAI_ASK") !== "1" && !root.customScenario; onTriggered: overlay.modeHook() }
    Timer { interval: 1500; repeat: true; running: Quickshell.env("MEETINGAI_GEOMETRY") === "1"; onTriggered: Geo.dump(overlay.geometryRoot(), overlay.ctl, "", overlay.winW, overlay.winH) }   // tests/check-geometry.py
    Timer { interval: 1000; repeat: true; running: overlay.compact; onTriggered: console.log("COMPACT " + JSON.stringify(overlay.compactDump())) }   // SCENARIO=compact (#138)
    Timer { interval: 10000; running: !root.customScenario; onTriggered: overlay.lastOpen = true }   // team scenario: Last time drawer
    Timer { interval: 2000; running: overlay.iv; onTriggered: overlay.recordHook(false) }   // interviewer: the consent banner
    Timer { interval: 6000; running: overlay.iv; onTriggered: overlay.recordHook(true) }
    Timer { interval: 16000; running: Quickshell.env("MEETINGAI_ASK") !== "1" && !root.customScenario; onTriggered: overlay.showLibrary(overlay.iv ? "candidate" : "settings") }
    Timer {
        interval: 4600; running: root.scenario === "stopping" || root.scenario === "inactivity"
        onTriggered: {
            var card = overlay.geometryRoot();
            var chipName = root.scenario === "stopping" ? "stopChip" : "inactivityChip";
            var chip = root.find(barWidget, chipName), notice = root.find(card, "stopNotice");
            root.snap = { chip: root.texts(chip), notice: root.texts(notice), paused: root.texts(card).indexOf("Paused: notes are stopping") >= 0 };
            root.click(chip);
            afterAct.start();
        }
    }
    Timer {   // team scenarios: the "Mentioned (n)" toggle takes the focus and is pressed (its Keys.onReturnPressed/Space call clicked(); no key injector in the dev shell)
        interval: 7000; running: root.scenario === "team" || root.scenario === "team-minor"
        onTriggered: {
            var card = overlay.geometryRoot(), tg = root.find(card, "minorToggle");
            var before = root.texts(card).indexOf("Check the status page sometime") >= 0;
            if (tg) { tg.forceActiveFocus(Qt.TabFocusReason); root.snap = { found: true, focused: tg.activeFocus, label: String(tg.Accessible.name), before: before }; tg.clicked(); }
            else root.snap = { found: false };
            minorDone.start();
        }
    }
    Timer {
        id: minorDone
        interval: 400
        onTriggered: {
            root.snap.after = root.texts(overlay.geometryRoot()).indexOf("Check the status page sometime") >= 0;
            console.log("MINOR " + JSON.stringify(root.snap));
        }
    }
    Timer {
        id: afterAct
        interval: 700
        onTriggered: {
            var card = overlay.geometryRoot();
            var chipName = root.scenario === "stopping" ? "stopChip" : "inactivityChip";
            root.snap.cleared = !root.find(barWidget, chipName) && !root.find(card, "stopNotice");
            console.log((root.scenario === "stopping" ? "STOPPING " : "INACTIVITY ") + JSON.stringify(root.snap));
            Qt.quit();
        }
    }
    Timer {
        interval: 250; repeat: true; running: root.scenario === "window-states"
        onTriggered: {
            var card = overlay.geometryRoot(), wi = root.find(card, "windowIdentity"), tip = root.barTip(barWidget);
            var v = wi ? String(wi.text) : "";
            if (v !== "" && v !== root.lastWin && tip.indexOf("Taking notes") === 0) {
                root.lastWin = v;
                console.log("WIN_STATE " + JSON.stringify({ view: v, tip: tip }));
                if (Quickshell.env("MEETINGAI_GEOMETRY") === "1") Geo.dump(card, overlay.ctl, v, overlay.winW, overlay.winH);
            }
        }
    }
    Connections {   // voice-command: every toast and filter change, so the check does not depend on when events land
        target: root.scenario === "voice-command" ? overlay : null
        function onToastTextChanged() { console.log("VOICE_CMD_SEEN " + JSON.stringify({ toast: overlay.toastText, filter: overlay.itemsFilter })); }
        function onItemsFilterChanged() { console.log("VOICE_CMD_SEEN " + JSON.stringify({ toast: overlay.toastText, filter: overlay.itemsFilter })); }
    }
    Timer {   // after both injected events (live-shots.sh: ~3.4 s and ~4.9 s)
        interval: 5600; running: root.scenario === "voice-command"
        onTriggered: {
            var card = overlay.geometryRoot();
            var tb = root.find(card, "toastBanner"), ip = root.find(card, "itemsPanel");
            console.log("VOICE_CMD_MATCH " + JSON.stringify({ toast: !!tb, toastText: root.texts(tb), items: !!ip, itemsText: root.texts(ip) }));
            Qt.quit();
        }
    }
    Timer {   // watch-alert: open profiles, add & save rule, close library, then inspect injected banner
        interval: 1000; running: root.scenario === "watch-alert"
        onTriggered: overlay.showLibrary("profiles")
    }
    Timer {
        interval: 1800; running: root.scenario === "watch-alert"
        onTriggered: root.click(root.find(overlay.geometryRoot(), "watchAdd"))
    }
    Timer {
        interval: 2200; running: root.scenario === "watch-alert"
        onTriggered: {
            var card = overlay.geometryRoot();
            var w = root.find(card, "watchWords0"), m = root.find(card, "watchMessage0"), s = root.find(card, "watchSuggestion0"), sev = root.find(card, "watchSeverity0_warning");
            if (w) w.text = "budget";
            if (m) m.text = "Budget mentioned";
            if (s) s.text = "Check Q4 numbers";
            root.click(sev);
            root.click(root.find(card, "watchSave"));
        }
    }
    Timer {   // the save's reply, while the profile page is still shown
        interval: 2700; running: root.scenario === "watch-alert"
        onTriggered: {
            var card = overlay.geometryRoot();
            console.log("WATCH_SAVED " + JSON.stringify({ saved: root.texts(root.find(card, "watchSaved")), error: root.texts(root.find(card, "watchError")) }));
        }
    }
    Timer {
        interval: 2900; running: root.scenario === "watch-alert"
        onTriggered: overlay.open('{"view":"answer"}')
    }
    Timer {
        interval: 5200; running: root.scenario === "watch-alert"
        onTriggered: {
            var card = overlay.geometryRoot(), b = root.find(card, "watchAlertBanner");
            console.log("WATCH_ALERT " + JSON.stringify({ visible: !!b, msg: root.texts(root.find(card, "watchAlertMessage")), sug: root.texts(root.find(card, "watchAlertSuggestion")) }));
            Qt.quit();
        }
    }
    Timer {   // speakers: open live meeting, wait >= 10.2 s for 2nd stats request, then open past meeting
        interval: 1000; running: root.scenario === "speakers"
        onTriggered: overlay.showMeeting("2")
    }
    Timer {
        interval: 12800; running: root.scenario === "speakers"
        onTriggered: {
            var card = overlay.geometryRoot();
            console.log("SPEAKERS_LIVE " + JSON.stringify({ text: root.texts(root.find(card, "speakersCard")) }));
            overlay.showMeeting("1");
        }
    }
    Timer {
        interval: 14800; running: root.scenario === "speakers"
        onTriggered: {
            var card = overlay.geometryRoot();
            console.log("SPEAKERS_PAST " + JSON.stringify({ text: root.texts(root.find(card, "speakersCard")) }));
        }
    }
    Timer {   // a full polling interval (10.2 s) after opening the past meeting: it must not be polled
        interval: 24000; running: root.scenario === "speakers"
        onTriggered: Qt.quit()
    }
    Timer {   // show-prompt: open settings, click Show live prompt, inspect dialog
        interval: 1000; running: root.scenario === "show-prompt"
        onTriggered: overlay.showLibrary("settings")
    }
    Timer {
        interval: 2000; running: root.scenario === "show-prompt"
        onTriggered: root.click(root.find(overlay.geometryRoot(), "showLivePrompt"))
    }
    Timer {
        interval: 3800; running: root.scenario === "show-prompt"
        onTriggered: {
            var card = overlay.geometryRoot(), dlg = root.find(card, "promptPreviewDialog");
            console.log("SHOW_PROMPT " + JSON.stringify({ visible: !!dlg, title: root.texts(root.find(card, "promptPreviewTitle")), text: root.texts(root.find(card, "promptPreviewText")) }));
        }
    }
    Timer {
        interval: 4600; running: root.scenario === "show-prompt"
        onTriggered: Qt.quit()
    }
    Timer {   // fallback-toast: capture transcriptCount before inject, then assert toast + unchanged count
        interval: 2500; running: root.scenario === "fallback-toast"
        onTriggered: root.linesBefore = overlay.transcriptCount
    }
    Timer {
        interval: 5000; running: root.scenario === "fallback-toast"
        onTriggered: {
            var card = overlay.geometryRoot(), tb = root.find(card, "toastBanner");
            console.log("FALLBACK_TOAST " + JSON.stringify({ toast: !!tb, text: root.texts(tb), before: root.linesBefore, after: overlay.transcriptCount }));
            Qt.quit();
        }
    }
    QtObject {   // stand-in for the shell's Bar host
        id: barStub
        property string position: "top"
        property bool vertical: false
        property int barSize: 32
        property var activePopout: null
        property string fontFamily: "monospace"
        property color barForeground: "#dddddd"
        property color urgent: "#ff5555"
        property bool foregroundAnimationEnabled: false
        function showTooltip(w, t) {}
        function hideTooltip(w) {}
        function run(cmd) {}
        function requestPopout(k) { activePopout = k; }
        function releasePopout(k) { activePopout = null; }
    }
    PanelWindow { // qmllint disable uncreatable-type
        anchors { top: true; left: true }
        implicitWidth: 320; implicitHeight: 36
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.layer: WlrLayer.Overlay
        color: "transparent"
        Rectangle { anchors.fill: parent; color: Commons.Color.bar.background }
        BarWidget { id: barWidget; bar: barStub; anchors.fill: parent }
    }
}
