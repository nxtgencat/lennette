pragma ComponentBehavior: Bound
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

// Watches the call state written by nixarchy.meeting-mode (CallState.qml) and offers to take
// notes, or records at once with auto_record_on_call (never in interviewer mode: consent stays
// manual). The daemon ends notes started for a call; this only shows its countdown and chip.
Item {
    id: root

    property var shell: null
    property var manifest: null

    Client { id: client }

    // Idle inhibit while recording. An inhibitor needs a mapped surface, and the bar may be hidden or absent and
    // the overlay closed, so it has its own 1x1 transparent background surface that takes no input.
    readonly property alias inhibitSurface: inhibitSurface
    readonly property alias idleInhibitor: idleInhibit
    PanelWindow { // qmllint disable uncreatable-type
        id: inhibitSurface
        objectName: "inhibitSurface"
        visible: client.recording
        implicitWidth: 1
        implicitHeight: 1
        color: "transparent"
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.namespace: "nixarchy-meetingai-inhibit"
        WlrLayershell.layer: WlrLayer.Background
        mask: Region {}
    }
    IdleInhibitor {
        id: idleInhibit
        objectName: "idleInhibit"
        window: inhibitSurface
        enabled: client.recording
    }
    readonly property var calls: client.calls   // titles stay in memory; never logged
    property string prevCall: "none"
    property double handledHandoff: 0   // the daemon's last handoff token acted on
    property double offeredFor: -1   // the call (its start) already offered or auto-started
    property double calledKey: 0     // the call (its start) that reached "call"; it may end through "maybe"
    property bool waiting: false     // a call came before the daemon or its settings were ready
    property double deferredKey: 0   // a call (its start) deferred during ordinary capture finishing
    property double retriedKey: 0    // the call (its start) already retried once after transient finishing
    property double stopGen: 0       // the countdown (daemon gen, a u64) already notified
    property bool chipShown: false   // the inactivity notification for this chip is up

    // One recording: a restart into the same meeting is a different recording
    function recId() { return String(client.state.meeting) + "@" + Number(client.state.since); }

    // The daemon keeps its one-time provider notice (e.g. the removed Gemini key) until this service asks.
    // The daemon ended the old notes because a different call began; once they are saved it offers a token and the new call gets its own.
    // meeting-mode keeps callSince across such a switch, so the call may already be marked as offered.
    function checkHandoff() {
        var h = client.state.handoff;
        if (typeof h !== "number" || h === root.handledHandoff || calls.call !== "call") return;
        root.handledHandoff = h;
        root.offeredFor = -1;
        root.react();
    }

    function checkFinishing() {
        if (client.state.finishing === true || client.recording || root.deferredKey === 0) return;
        var k = root.deferredKey;
        root.deferredKey = 0;
        if (calls.call !== "call" || (calls.since || 1) !== k || root.retriedKey === k) return;
        root.retriedKey = k;
        root.offeredFor = -1;
        root.react();
    }

    Connections {
        target: client
        function onConnectedChanged() {
            if (!client.connected) { root.deferredKey = 0; root.retriedKey = 0; return; }
            client.send("notice.take", {}, function(r) {
                if (r.ok && r.data && r.data.text) Quickshell.execDetached(["notify-send", "-a", "nixarchy-meetingai", "nixarchy-meetingai", String(r.data.text)]);
            });
        }
    }

    // notify-send -A waits, then prints the chosen action id.
    Component {
        id: notifier
        Process {
            id: p
            property string actionName: ""
            property string then: ""
            property double key: 0
            property double handoff: 0
            property string meeting: ""
            property var actions: []   // several actions: the chosen id is acted on as is
            stdout: StdioCollector {
                onStreamFinished: {
                    var id = String(text).trim();
                    if (p.actions.length > 0) { if (p.actions.indexOf(id) >= 0) root.act(id, p.key, p.meeting, p.handoff); }
                    else if (id === p.actionName) root.act(p.then, p.key, p.meeting, p.handoff);
                }
            }
            onExited: p.destroy()
        }
    }

    // The overlay's consent banner lives in another Client, so a refused start (candidate not told,
    // or local_only) is shown as a notification here; the interviewer then starts it from the overlay.
    function startNotes(quiet, title, reason) {
        var key = calls.since || 1;
        var args = title ? { new: true, title: title } : { new: true };
        if (reason) args.reason = reason;
        client.send("record.start", args, function(r) {
            var e = String(r.error || "");
            if (r.ok) { if (!quiet) Quickshell.execDetached(["notify-send", "-a", "nixarchy-meetingai", "nixarchy-meetingai", "Taking notes"]); return; }
            var transient = e.indexOf("Finishing the previous transcript") === 0 || e.indexOf("the previous meeting is still being saved") === 0;
            if (transient && reason === "call" && root.retriedKey !== key) {
                if (calls.call === "call" && (calls.since || 1) === key) {
                    root.offeredFor = -1;
                    if (client.state.finishing === true) {
                        root.deferredKey = key;
                    } else {
                        root.retriedKey = key;
                        root.react();
                    }
                }
                return;
            }
            if (!quiet && e.indexOf("language_unsupported: ") === 0) {
                root.offer(e.replace("language_unsupported: ", "Recording was not started: "), "no", "Dismiss", key);
                return;
            }
            Quickshell.execDetached(["notify-send", "-a", "nixarchy-meetingai", "nixarchy-meetingai", e.replace(/^(consent_required|local_only|language_unsupported): /, "") + (e.indexOf("consent_required: ") === 0 ? " Open the overlay and start recording." : "")]);
        });
    }

    // An old notification must not act on a later call: Take needs the offered call still on, Stop must not hit a newer call's notes.
    // Keep carries the daemon's gen, so a stale answer is refused there.
    function act(what, key, meeting, handoff) {
        if (what === "start") {
            if (calls.call === "call" && (calls.since || 1) === key && !client.recording && client.state.handoff_pending !== true && handoff === root.handledHandoff)
                root.startNotes(true, calls.title);
        } else if (what === "stop") {
            if (!(calls.call === "call" && (calls.since || 1) !== key) && client.recording && root.recId() === meeting)
                client.send("record.stop", { reason: "notification" });
        } else if (what === "keep") {
            client.send("record.keep", { gen: key });
            root.calledKey = 0;   // kept: the end of this call needs no "still recording" offer
        } else if (what === "chipstop") {
            if (client.recording && root.recId() === meeting) client.send("record.stop", { reason: "inactivity_chip" });
        } else if (what === "open") {
            if (root.shell) root.shell.summon("nixarchy.meetingai", JSON.stringify({ meeting: meeting }));
        } else if (what === "copy") {
            // The daemon rechecks privacy now: a meeting made local-only since the notification is refused.
            client.send("notes.summary", { meeting: meeting }, function(r) {
                if (r.ok && r.data) client.copy(String(r.data.text));
                else Quickshell.execDetached(["notify-send", "-a", "nixarchy-meetingai", "nixarchy-meetingai", "These notes stay on this machine; nothing was copied."]);
            });
        } else if (what === "discard") {
            client.send("session.discard", { id: meeting }, function(r) {
                var e = String(r.error || "");
                if (r.ok || e.indexOf("not_discardable:") === 0) return;   // gone, or the daemon says keep it
                if (e.indexOf("needs_confirmation:") === 0) { if (root.shell) root.shell.summon("nixarchy.meetingai", JSON.stringify({ meeting: meeting })); return; }
                Quickshell.execDetached(["notify-send", "-a", "nixarchy-meetingai", "nixarchy-meetingai", e]);
            });
        }
    }

    // The title only, never notes text; Copy summary only when the daemon said the meeting is not local-only.
    function notesReady(meeting, title, canCopy) {
        var command = ["notify-send", "-a", "nixarchy-meetingai", "-A", "open=Open"];
        if (canCopy) command.push("-A", "copy=Copy summary");
        command.push("-A", "no=Not now", "nixarchy-meetingai", title !== "" ? "Notes ready: " + title : "Notes ready");
        notifier.createObject(root, { command: command, running: true, actions: canCopy ? ["open", "copy"] : ["open"], meeting: meeting });
    }

    // The event carries the id only: the title comes from session.list when the meeting is in its newest rows.
    function offerDiscard(meeting) {
        client.send("session.list", {}, function(r) {
            var row = r.ok && Array.isArray(r.data) ? r.data.find(function(s) { return s.kind === "meeting" && String(s.id) === String(meeting); }) : null;
            root.offer((row ? String(row.title) : "This session") + " looks like it wasn't a meeting.", "discard", "Discard", 0, meeting);
        });
    }

    function offer(body, action, label, key, meeting, timeoutMs, handoff) {
        var command = ["notify-send", "-a", "nixarchy-meetingai", "-A", action + "=" + label];
        if (action !== "no" && action !== "keep") command.push("-A", "no=" + (action === "discard" ? "Keep" : "Not now"));
        if (timeoutMs !== undefined) command.push("-t", String(timeoutMs));
        command.push("nixarchy-meetingai", body);
        var p = notifier.createObject(root, {
            command: command,
            running: true,
            actionName: action,
            key: key,
            handoff: handoff === undefined ? root.handledHandoff : handoff,
            meeting: meeting || "",
            then: action === "take" ? "start" : action === "chipstop" ? "chipstop" : action
        });
    }

    // A call is on and nobody is taking notes: record (consent stays manual, so never in interviewer mode) or offer.
    // Once per call, whether it comes from the state change or from meeting-mode's hook.
    function react() {
        var key = calls.since || 1;
        if (calls.call !== "call" || client.recording || root.offeredFor === key) return "idle";
        if (client.state.handoff_pending === true) return "idle";   // the old notes are being saved; checkHandoff() starts this call's notes when they are
        if (client.state.finishing === true) { root.deferredKey = key; root.waiting = false; return "waiting"; }   // ordinary capture drain; checkFinishing() retries once if still current
        if (!client.connected || !client.settingsReady) { root.waiting = true; return "waiting"; }   // settings decide auto-record
        root.waiting = false;
        root.offeredFor = key;
        if (client.settings.auto_record_on_call === true && client.settings.meeting_mode !== "interviewer") {
            root.startNotes(false, calls.title, "call");
            return "recording";
        }
        root.offer("A call started" + (calls.app ? " in " + calls.app : ""), "take", "Take notes", key);
        return "offered";
    }

    Connections {
        target: client
        function onMeetingDiscardable(meeting) { root.offerDiscard(meeting); }
        function onSettingsReadyChanged() {
            if (client.settingsReady && root.waiting) root.react();
        }
        function onNotesReady(meeting, local) {
            var id = String(meeting);
            client.send("session.list", {}, function(r) {
                var row = r.ok ? (r.data || []).find(function(s) { return s.kind === "meeting" && String(s.id) === id; }) : null;
                root.notesReady(id, row ? String(row.title || "") : "", local === false);   // outside the newest 40: "Notes ready"
            });
        }
        function onRecordingChanged() {
            if (!client.recording) { root.stopGen = 0; root.chipShown = false; }
        }
        function onStateChanged() {
            root.checkHandoff();
            root.checkFinishing();
            var st = client.state.stopping;
            if (st && st.gen !== root.stopGen) {
                root.stopGen = st.gen;
                root.offer(st.reason === "call_end" ? "The call ended. Notes stop in " + st.in_s + " s." : "No sound for a while. Notes stop in " + st.in_s + " s.", "keep", "Keep recording", st.gen, root.recId(), 30000);
            } else if (!st) root.stopGen = 0;
            var chip = client.state.inactivity_chip;
            if (chip && !root.chipShown) {
                root.chipShown = true;
                root.offer("No sound for " + chip.minutes + " min.", "chipstop", "Stop notes", 1, root.recId());
            } else if (!chip) root.chipShown = false;
        }
    }

    Connections {
        target: root.calls
        function onCallChanged() {
            root.prevCall = root.calls.call;
            root.checkHandoff();
            if (root.calls.call === "call") root.calledKey = root.calls.since || 1;   // also a call already on at startup
            if (!root.calls.seen) return;
            if (client.connected) client.send("calendar.refresh", {});
            if (root.calls.call === "call") {
                if ((root.calls.since || 1) !== root.deferredKey) root.deferredKey = 0;
                root.react();
            } else if (root.calls.call === "maybe" && (root.calls.since || 1) !== root.calledKey) {
                root.calledKey = 0;   // a different call
                root.deferredKey = 0;
            } else if (root.calls.call === "none") {
                // "call" may end through "maybe": the daemon ends notes it owns; the rest stay, so say so
                if (root.calledKey !== 0 && client.recording && !client.state.for_call)
                    root.offer("The call ended. Notes are still recording.", "stop", "Stop notes", root.calledKey, root.recId());
                root.calledKey = 0;
                root.waiting = false;
                root.deferredKey = 0;
            }
        }
    }

    function notifyError(text) { Quickshell.execDetached(["notify-send", "-a", "nixarchy-meetingai", "nixarchy-meetingai", String(text)]); }
    // A key command for the current recording; the answer view opens on success, errors become a notification.
    function ask(cmd, args) {
        client.send(cmd, args, function(r) {
            if (r.ok) { if (root.shell) root.shell.summon("nixarchy.meetingai", "{\"view\":\"answer\"}"); }
            else root.notifyError(r.error || "request failed");
        });
    }
    function catchUp() { root.ask("chat.catch_up", {}); }
    function askRecent() { root.ask("chat.ask_recent", {}); }
    function bookmark() {
        client.send("bookmark.now", {}, function(r) { root.notifyError(r.ok ? "Bookmarked" : (r.error || "request failed")); });
    }
    function meetings() { if (root.shell) root.shell.summon("nixarchy.meetingai", "{\"library\":\"restore\"}"); }
    function pause() {
        client.send("record.pause", { on: client.state.paused !== true }, function(r) { if (!r.ok) root.notifyError(r.error || "request failed"); });
    }

    // omarchy-shell meetingai toggle
    IpcHandler {
        target: "meetingai"
        function offer(): string {
            calls.reloadNow();   // an IPC may beat the file watcher
            root.checkHandoff();
            return root.react();
        }
        function show(): string {
            return root.shell && root.shell.summon("nixarchy.meetingai", "{}") ? "ok" : "unavailable";
        }
        function catchUp(): string { root.catchUp(); return "ok"; }
        function askRecent(): string { root.askRecent(); return "ok"; }
        function bookmark(): string { root.bookmark(); return "ok"; }
        function meetings(): string { root.meetings(); return "ok"; }
        function pause(): string { root.pause(); return "ok"; }
        function toggle(): string {
            return root.shell && root.shell.toggle("nixarchy.meetingai", "{}") ? "ok" : "unavailable";
        }
    }
}
