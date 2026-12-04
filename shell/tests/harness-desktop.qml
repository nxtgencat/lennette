import QtQuick
import Quickshell

// Desktop polish (#127): copy buttons (answer while streaming, a line, a shortened line, notes), then the
// notes-ready notification: dismiss, Copy, a refused Copy, local and missing flags, non-final and failed
// casts, Open for a meeting outside the list and for a listed one, a single-action offer (keep), and idle
// inhibit on its own surface while recording, with the overlay closed and no bar.
// The fake (--desktop) streams one plain line, one shortened line and an answer with no answer.done.
// Phases are 400 ms apart.
ShellRoot {
    id: root
    property int phase: 0
    property var out: ({})
    function find(it, name, depth) {
        if (!it || !it.visible || (depth || 0) > 60) return null;
        if (it.objectName === name) return it;
        var kids = it.children || [];
        for (var i = 0; i < kids.length; i++) { var f = find(kids[i], name, (depth || 0) + 1); if (f) return f; }
        return null;
    }
    function findAll(it, name, acc, depth) {
        if (!it || !it.visible || (depth || 0) > 60) return acc;
        if (it.objectName === name) acc.push(it);
        var kids = it.children || [];
        for (var i = 0; i < kids.length; i++) findAll(kids[i], name, acc, (depth || 0) + 1);
        return acc;
    }
    function rowItem(it, lineId, depth) {
        if (!it || !it.visible || (depth || 0) > 60) return null;
        if (it.lineId === lineId) return it;
        var kids = it.children || [];
        for (var i = 0; i < kids.length; i++) { var f = rowItem(kids[i], lineId, (depth || 0) + 1); if (f) return f; }
        return null;
    }
    function texts(it, depth) {
        if (!it || (depth || 0) > 60) return "";
        var s = typeof it.text === "string" ? it.text : "", kids = it.children || [];
        for (var i = 0; i < kids.length; i++) s += " " + texts(kids[i], (depth || 0) + 1);
        return s;
    }
    function ready(meeting, extra) { return Object.assign({ event: "notes.updated", meeting: meeting, status: "ready", final: true }, extra || {}); }
    // The stub prints `action` for the next notification, then the daemon casts `event`.
    function scenario(action, event) { tc.send("test.action", { id: action }, function() { tc.send("test.cast", { event: event }); }); }
    function click(it) { if (it) it.clicked(); return !!it; }
    function clip() { return String(Quickshell.clipboardText); }
    function lineButton(card, lineId, name) { var r = root.rowItem(card, lineId); return r ? root.find(r, name) : null; }
    function openNotes(card, title) {
        var all = root.findAll(card, "openNotes", []);
        for (var i = 0; i < all.length; i++) if (String(all[i].accName).indexOf(title) >= 0) { all[i].clicked(); return true; }
        return false;
    }

    property var summoned: []
    QtObject {   // stand-in for the shell: summon hands the payload to the overlay's open(), as Omarchy's shell does
        id: shellStub
        function summon(id, payload) { root.summoned.push(payload); overlay.open(payload); return true; }
        function toggle(id, payload) { return true; }
    }
    Client { id: tc }
    Service { id: svc; shell: shellStub }
    Overlay { id: overlay; Component.onCompleted: overlay.open("{}") }
    Timer {
        interval: 400; repeat: true; running: true
        onTriggered: {
            root.phase++;
            var card = overlay.geometryRoot(), b;
            if (root.phase === 4) {
                b = root.find(card, "copyAnswer");
                root.out.answerCopyWhileStreaming = !!b;
                root.click(b);
                root.out.answerClip = root.clip();
                root.out.answerCopied = !!b && b.text === "Copied";
            } else if (root.phase === 9) {   // 2 s later: back to Copy
                b = root.find(card, "copyAnswer");
                root.out.answerReverted = !!b && b.text === "Copy";
                root.click(root.lineButton(card, "desk-1", "rowMore"));
            } else if (root.phase === 10) {
                b = root.lineButton(card, "desk-1", "copyLine");
                root.click(b);
                root.out.lineClip = root.clip();
                root.out.lineCopied = !!b && b.text === "Copied";
            } else if (root.phase === 11) {   // the actions stay open while "Copied" shows
                b = root.lineButton(card, "desk-1", "copyLine");
                root.out.lineFeedbackVisible = !!b && b.text === "Copied";
            } else if (root.phase === 15) {   // then the actions close
                root.out.lineActionsClosed = !root.lineButton(card, "desk-1", "copyLine");
                root.click(root.lineButton(card, "desk-long", "rowMore"));
            } else if (root.phase === 16) {
                root.click(root.lineButton(card, "desk-long", "copyLine"));
            } else if (root.phase === 18) {
                root.out.shortenedClip = root.clip();
                overlay.showLibrary("restore");
            } else if (root.phase === 19) overlay.showLibrary("settings");   // the session list loads on a tab change
            else if (root.phase === 20) overlay.showLibrary("restore");
            else if (root.phase === 22) root.openNotes(card, "Fake standup");
            else if (root.phase === 25) {
                b = root.find(card, "copyNotes");
                root.click(b);
                root.out.notesClip = root.clip();
                root.out.notesCopied = !!b && b.text === "Copied";
            } else if (root.phase === 26) root.scenario("", root.ready("1", { local: false }));   // dismissed
            else if (root.phase === 30) {   // 2 s after Copy notes: back to its label
                b = root.find(card, "copyNotes");
                root.out.notesReverted = !!b && b.text === "Copy notes";
                root.scenario("copy", root.ready("1", { local: false }));
            }
            else if (root.phase === 34) {
                root.out.copyClip = root.clip();
                Quickshell.clipboardText = "Kept value";
                tc.send("test.refuse_summary", { on: true }, function() { root.scenario("copy", root.ready("1", { local: false })); });
            } else if (root.phase === 38) {
                root.out.refusedClip = root.clip();
                tc.send("test.refuse_summary", { on: false }, function() { root.scenario("", root.ready("1", { local: true })); });
            } else if (root.phase === 41) root.scenario("", root.ready("1"));   // no local flag: no Copy
            else if (root.phase === 44) {
                tc.send("test.cast", { event: { event: "notes.updated", meeting: "1", status: "ready" } });   // not final
                tc.send("test.cast", { event: root.ready("1", { status: "failed", local: false }) });
            } else if (root.phase === 47) root.scenario("open", root.ready("99", { local: false }));   // not in session.list
            else if (root.phase === 50) {
                root.out.openOutside = root.texts(root.find(card, "notesTitle")).trim();
                root.scenario("open", root.ready("1", { local: false }));   // the Library is already open
            } else if (root.phase === 53) {
                root.out.openListed = root.texts(root.find(card, "notesTitle")).trim();
                tc.send("test.action", { id: "keep" }, function() { svc.offer("Keep test", "keep", "Keep recording", 42); });
            } else if (root.phase === 54) {   // idle inhibit, with the overlay closed and no bar in this harness
                overlay.close();
                root.out.inhibitOffIdle = !svc.inhibitSurface.visible && !svc.idleInhibitor.enabled;
                tc.send("test.recording", { on: true });
            } else if (root.phase === 56) {
                root.out.inhibitOnRecording = svc.inhibitSurface.visible && svc.idleInhibitor.enabled && svc.idleInhibitor.window === svc.inhibitSurface && !overlay.opened;
                tc.send("test.recording", { on: false });
            } else if (root.phase === 58) {
                root.out.inhibitOffAfterStop = !svc.inhibitSurface.visible && !svc.idleInhibitor.enabled;
                root.out.summoned = root.summoned;
                console.log("DESKTOP " + JSON.stringify(root.out));
                Qt.quit();
            }
        }
    }
}
