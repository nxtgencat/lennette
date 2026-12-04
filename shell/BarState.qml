pragma Singleton
import QtQuick

// Shared by the overlay and the bar widget: whether the overlay is open, and whether an answer
// finished while it was closed (the bar's "Answer ready" chip).
QtObject {
    property bool overlayOpen: false
    property bool answerUnseen: false
}
