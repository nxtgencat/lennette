import QtQuick
import Quickshell
import qs.Commons

// The bar menu, status chips and key commands (#126) against fake-daemon.py --bar. The overlay starts closed;
// the service's summon opens it, as the shell does. One step per tick; the result is dumped as BAR {...}.
ShellRoot {
    id: root
    property int step: 0
    property var out: ({})
    property string frozen: ""
    property string frozenRec: ""
    function labels() { return bar.menuModel.map(function(m) { return m.label; }).join("|"); }

    QtObject {   // stand-in for the shell's plugin host
        id: shellStub
        function summon(id, payload) { overlay.open(payload); return true; }
        function toggle(id, payload) { overlay.open(payload); return true; }
        function hide(id) {}
    }
    Service { id: service; shell: shellStub }
    Overlay { id: overlay }
    Client { id: ctl }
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
        function run(cmd) { console.log("RUN " + cmd); }
        function requestPopout(k) { activePopout = k; }
        function releasePopout(k) { activePopout = null; }
    }
    PanelWindow { // qmllint disable uncreatable-type
        anchors { top: true; left: true; right: true }
        implicitHeight: 32
        color: "#202020"
        BarWidget { id: bar; bar: barStub; anchors.fill: parent }
    }

    readonly property var steps: [
        function() { root.out.idleMenu = root.labels(); root.out.idleChip = bar.statusText; overlay.nowOpen = false; },
        function() { bar.choose("record.start"); },
        function() { root.out.recMenu = root.labels(); root.out.recChip = bar.statusText; ctl.send("test.bar", { cloud: true }); },
        function() { root.out.cloudChip = bar.statusText; ctl.send("test.bar", { mic: false }); },
        function() { root.out.micChip = bar.statusText; ctl.send("test.bar", { system: false }); },
        function() { root.out.bothChip = bar.statusText; ctl.send("test.bar", { mic: true }); },
        function() { root.out.sysChip = bar.statusText; ctl.send("test.bar", { system: true }); },
        function() { ctl.send("test.answer_done", {}); },   // the overlay is closed
        function() { root.out.answerChip = bar.statusText; root.out.unseen = BarState.answerUnseen; service.meetings(); },
        function() {
            root.out.afterOpenChip = bar.statusText; root.out.unseenAfterOpen = BarState.answerUnseen; root.out.libraryAfterMeetings = overlay.library;
            service.askRecent();
        },
        function() { root.out.libraryAfterAsk = overlay.library; root.out.nowOpenAfterAsk = overlay.nowOpen; overlay.nowOpen = false; service.meetings(); },
        function() { root.out.libraryAgain = overlay.library; service.catchUp(); },
        function() { root.out.libraryAfterCatchUp = overlay.library; root.out.nowOpenAfterCatchUp = overlay.nowOpen; service.bookmark(); },
        function() { bar.choose("record.pause"); },
        function() { root.out.pausedChip = bar.statusText; root.out.pausedMenu = root.labels(); root.frozen = bar.timer; root.frozenRec = overlay.elapsed; },
        function() {},
        function() {},
        function() { root.out.timerFrozen = bar.timer === root.frozen; root.out.recFrozen = overlay.elapsed === root.frozenRec; service.pause(); },   // the IPC toggles: resume
        function() { root.out.resumedChip = bar.statusText; root.out.resumedMenu = root.labels(); ctl.send("test.fail", { on: true }); },
        function() { service.catchUp(); },
        function() { service.askRecent(); },
        function() { service.bookmark(); },
        function() { bar.choose("record.stop"); },
        function() { service.pause(); },   // idle: "Not recording"
        function() { root.out.stoppedMenu = root.labels(); },
        function() { console.log("BAR " + JSON.stringify(root.out)); Qt.quit(); }
    ]
    Timer {
        interval: 500; repeat: true; running: true
        onTriggered: { if (root.step < root.steps.length) root.steps[root.step++](); }
    }
}
