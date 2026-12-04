import QtQuick
import Quickshell

// The discard offer end to end: Service (notification, session.discard, the summon payload) and Overlay (showMeeting, the notes header).
ShellRoot {
    id: root
    property int phase: 0
    property var result: ({ summons: [] })
    Overlay { id: overlay; Component.onCompleted: overlay.open("{}") }
    Service {
        shell: QtObject {
            function summon(id, payload) { root.result.summons.push(payload); overlay.open(payload); return true; }
        }
    }

    function find(item, name) {
        if (!item || !item.visible) return null;
        if (item.objectName === name) return item;
        var children = item.children || [];
        for (var i = 0; i < children.length; i++) {
            var match = root.find(children[i], name);
            if (match) return match;
        }
        return null;
    }

    Timer {
        interval: 500
        repeat: true
        running: true
        onTriggered: {
            var card = overlay.geometryRoot();
            root.phase++;
            if (root.phase === 15) {   // after the four events (1.5 s apart): the overlay was summoned at meeting 99, absent from session.list
                root.result.openedAbsent = !!root.find(card, "notesDiscard");
                overlay.showMeeting(1);
            } else if (root.phase === 19) {
                root.result.noDiscardWhenFalse = !root.find(card, "notesDiscard");
                overlay.showMeeting(3);
            } else if (root.phase === 24) {
                var discard = root.find(card, "notesDiscard");
                root.result.discardWhenTrue = !!discard;
                if (discard) discard.clicked();
            } else if (root.phase === 27) {
                var ok = root.find(card, "confirmOk");
                root.result.confirmOpened = !!ok;
                if (ok) ok.clicked();   // confirm: the discard must reach the daemon as a discard
            } else if (root.phase === 29) {
                console.log("DISCARD " + JSON.stringify(root.result));
                Qt.quit();
            }
        }
    }
}
