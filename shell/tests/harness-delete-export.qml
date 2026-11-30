import QtQuick
import Quickshell

ShellRoot {
    id: root
    property int phase: 0
    property var result: ({})
    Overlay { id: overlay; Component.onCompleted: overlay.open("{}") }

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

    function click(card, name) {
        var button = root.find(card, name);
        if (button && button.enabled) button.clicked();
    }

    Timer {
        interval: 750
        repeat: true
        running: true
        onTriggered: {
            var card = overlay.geometryRoot();
            root.phase++;
            if (root.phase === 1) overlay.showLibrary("settings");
            else if (root.phase === 2) overlay.showLibrary("restore");
            else if (root.phase === 3) root.click(root.find(card, "openNotes"), "rowMore");
            else if (root.phase === 4) root.click(root.find(card, "openNotes"), "deleteSession");
            else if (root.phase === 5) {
                var cancel = root.find(card, "confirmCancel");
                root.result.meetingChoice = !!root.find(card, "confirmAlt") && !!cancel && cancel.activeFocus;
                root.click(card, "confirmOk");
            } else if (root.phase === 6) {
                var meeting = root.find(card, "exportStatus");
                root.result.meetingKept = !!meeting && String(meeting.text).indexOf("Export kept at /tmp/meeting-preview") >= 0;
                overlay.showLibrary("candidate");
            } else if (root.phase === 7) overlay.candidateHook("delete");
            else if (root.phase === 8) root.click(card, "confirmAlt");
            else if (root.phase === 9) {
                var candidate = root.find(card, "candidateDeleteOutcome");
                root.result.candidateKeptEdit = !!candidate && String(candidate.text).indexOf("Kept 1 edited or legacy file") >= 0 &&
                    String(candidate.text).indexOf("user.md") >= 0;
                console.log("DELETE_EXPORT " + JSON.stringify(root.result));
                Qt.quit();
            }
        }
    }
}
