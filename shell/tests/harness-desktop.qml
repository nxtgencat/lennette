import QtQuick
import Quickshell

// Desktop polish (#127): copy buttons (answer while streaming, a line, a shortened line, notes).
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
    function click(it) { if (it) it.clicked(); return !!it; }
    function clip() { return String(Quickshell.clipboardText); }
    function lineButton(card, lineId, name) { var r = root.rowItem(card, lineId); return r ? root.find(r, name) : null; }
    function openNotes(card, title) {
        var all = root.findAll(card, "openNotes", []);
        for (var i = 0; i < all.length; i++) if (String(all[i].accName).indexOf(title) >= 0) { all[i].clicked(); return true; }
        return false;
    }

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
                console.log("DESKTOP " + JSON.stringify(root.out));
                Qt.quit();
            }
        }
    }
}
