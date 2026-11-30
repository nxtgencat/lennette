pragma ComponentBehavior: Bound
// qmllint disable missing-property
// ^ qs.Commons / qs.Ui expose nested QtObjects the linter cannot type
import QtQuick
import qs.Commons
import qs.Commons as Commons

// The overlay's confirmation dialog: covers the whole card, text at the overlay's size.
// (qs.Ui ConfirmDialog cannot follow the text-size setting.) Cancel has the focus first;
// Tab and the arrow keys move between the two buttons, Escape cancels.
FocusScope {
    id: root

    required property var theme
    property bool opened: false
    property string message: ""
    property string detail: ""
    property string confirmText: "Confirm"
    property string altText: ""
    property var yes: null
    property var alt: null
    property bool asyncMode: false
    property bool busy: false
    property Item returnTo: null   // what had the focus when the dialog opened; it gets it back on close

    function ask(message, confirmText, yes, options) {
        if (!root.opened) root.returnTo = root.Window.window ? root.Window.window.activeFocusItem : null;
        var opts = options || {};
        root.message = message;
        root.detail = String(opts.detail || "");
        root.confirmText = confirmText;
        root.altText = String(opts.altText || "");
        root.yes = yes;
        root.alt = opts.alt || null;
        root.asyncMode = opts.async === true;
        root.busy = false;
        root.opened = true;
        cancel.forceActiveFocus();
    }
    function close() {
        var back = root.returnTo;
        root.returnTo = null; root.opened = false; root.yes = null; root.alt = null;
        root.altText = ""; root.detail = ""; root.asyncMode = false; root.busy = false;
        // a hidden FocusScope keeps no focus: without this Escape would reach nothing
        if (back && back.visible) back.forceActiveFocus(); else root.parent.forceActiveFocus();
    }
    function finish(ok, errMsg, disableAlt) {
        root.busy = false;
        if (ok) { root.close(); return; }
        root.detail = String(errMsg || "Request failed.");
        if (disableAlt) { root.altText = ""; root.alt = null; }
        cancel.forceActiveFocus();
    }
    function run(fn) {
        if (!fn || root.busy) return;
        if (root.asyncMode) {
            root.busy = true;
            root.detail = "";
            fn(root.finish);
        } else {
            root.close();
            fn();
        }
    }

    visible: opened
    Keys.onPressed: function(e) {
        if (!root.opened) return;
        if (e.key === Qt.Key_Escape) { if (!root.busy) root.close(); e.accepted = true; }
        else if (e.key === Qt.Key_Tab || e.key === Qt.Key_Backtab || e.key === Qt.Key_Left || e.key === Qt.Key_Right) {
            var btns = altBtn.visible ? [cancel, ok, altBtn] : [cancel, ok];
            var idx = btns.indexOf(btns.filter(function(b) { return b.activeFocus; })[0]);
            var step = (e.key === Qt.Key_Backtab || e.key === Qt.Key_Left) ? -1 : 1;
            btns[(idx < 0 ? 0 : (idx + step + btns.length) % btns.length)].forceActiveFocus();
            e.accepted = true;
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: root.theme.radius
        color: Qt.alpha(Commons.Color.background, 0.75)
        MouseArea { anchors.fill: parent; onClicked: { if (!root.busy) root.close(); } }
    }
    Rectangle {
        anchors.centerIn: parent
        width: Math.min(parent.width - Style.space(40), Math.round(Style.space(440) * root.theme.ts))
        height: col.implicitHeight + root.theme.padY * 2
        radius: root.theme.radius
        color: Qt.rgba(Commons.Color.popups.background.r, Commons.Color.popups.background.g, Commons.Color.popups.background.b, 1)
        border.width: Style.normalBorderWidth
        border.color: Commons.Color.accent
        Accessible.role: Accessible.Dialog
        Accessible.name: root.message
        MouseArea { anchors.fill: parent }
        Column {
            id: col
            x: root.theme.padX; y: root.theme.padY
            width: parent.width - root.theme.padX * 2
            spacing: root.theme.section
            UiText { width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: root.message; color: Commons.Color.popups.text; font.pixelSize: root.theme.body; lineHeight: root.theme.leading }
            UiText {
                objectName: "confirmDetail"
                visible: root.detail !== ""
                width: parent.width
                textFormat: Text.PlainText
                wrapMode: Text.Wrap
                text: root.detail
                color: Commons.Color.popups.text
                opacity: root.theme.dim
                font.pixelSize: root.theme.caption
                lineHeight: root.theme.leading
            }
            Flow {
                width: parent.width
                layoutDirection: Qt.RightToLeft
                spacing: root.theme.gap
                IconButton { id: altBtn; objectName: "confirmAlt"; visible: root.altText !== ""; enabled: !root.busy; opacity: enabled ? 1 : 0.5; ts: root.theme.ts; text: root.altText; bordered: true; onClicked: root.run(root.alt) }
                IconButton { id: ok; objectName: "confirmOk"; enabled: !root.busy; opacity: enabled ? 1 : 0.5; ts: root.theme.ts; text: root.confirmText; bordered: true; onClicked: root.run(root.yes) }
                IconButton { id: cancel; objectName: "confirmCancel"; enabled: !root.busy; opacity: enabled ? 1 : 0.5; ts: root.theme.ts; text: "Cancel"; bordered: true; onClicked: root.close() }
            }
        }
    }
}
