import QtQuick
import Quickshell
import qs.Commons

// Series suggestion in the Library notes header (#124): make with and without earlier meetings, Not now,
// reopen, Leave, join, and a late series.suggest reply for a meeting no longer selected.
// The fake (--series-suggest) answers meeting 1 ("Fake standup") after 0.6 s; phases are 500 ms apart.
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
    function texts(it, depth) {
        if (!it || (depth || 0) > 60) return "";
        var s = typeof it.text === "string" ? it.text : "", kids = it.children || [];
        for (var i = 0; i < kids.length; i++) s += " " + texts(kids[i], (depth || 0) + 1);
        return s;
    }
    function row(card, title) {
        var all = root.findAll(card, "openNotes", []);
        for (var i = 0; i < all.length; i++) if (String(all[i].accName).indexOf(title) >= 0) return all[i];
        return null;
    }
    function open(card, title) { var r = root.row(card, title); if (r) r.clicked(); }
    function click(card, name) { var b = root.find(card, name); if (b) b.clicked(); return !!b; }
    function shownText(card, name) { var it = root.find(card, name); return !it ? "" : typeof it.text === "string" ? String(it.text) : root.texts(it).trim(); }

    Overlay { id: overlay; Component.onCompleted: overlay.open("{}") }
    Timer {
        interval: 500; repeat: true; running: true
        onTriggered: {
            root.phase++;
            var card = overlay.geometryRoot();
            if (root.phase === 2) overlay.showLibrary("restore");
            else if (root.phase === 4) overlay.showLibrary("settings");   // the session list loads on a tab change
            else if (root.phase === 5) overlay.showLibrary("restore");
            else if (root.phase === 7) root.open(card, "Fake standup");
            else if (root.phase === 9) {
                root.out.make = root.shownText(card, "seriesMake");
                root.out.earlier = root.shownText(card, "seriesEarlier");
                root.out.rowHiddenBefore = !root.find(card, "seriesRow");
                root.out.notNow = root.click(card, "seriesNotNow");
            } else if (root.phase === 10) {
                root.out.hiddenAfterNotNow = !root.find(card, "seriesSuggest");
                root.open(card, "Quick sync");
            } else if (root.phase === 11) root.open(card, "Fake standup");   // reopening brings the offer back
            else if (root.phase === 13) {
                root.out.backAfterReopen = !!root.find(card, "seriesSuggest");
                root.click(card, "seriesMake");   // earlier meetings ticked by default
            } else if (root.phase === 15) {
                root.out.joined = root.shownText(card, "seriesRow");
                root.out.offerGone = !root.find(card, "seriesSuggest");
                root.click(card, "seriesLeave");
            } else if (root.phase === 17) {
                root.out.leftRowGone = !root.find(card, "seriesRow");
                var chk = root.find(card, "seriesBackfill");
                if (chk) chk.toggled();   // untick: only this meeting
                root.click(card, "seriesMake");
            } else if (root.phase === 19) {
                root.click(card, "seriesLeave");
            } else if (root.phase === 21) {
                root.open(card, "Fake standup");   // its series.suggest reply comes 0.6 s late...
                root.open(card, "Quick sync");     // ...after Quick sync is selected
            } else if (root.phase === 23) {
                root.out.lateDropped = root.shownText(card, "seriesMake");
                root.click(card, "seriesMake");    // joins the existing series of Quick sync
            } else if (root.phase === 25) {
                root.out.joinRow = root.shownText(card, "seriesRow");
                console.log("SERIES " + JSON.stringify(root.out));
                Qt.quit();
            }
        }
    }
}
