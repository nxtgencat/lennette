pragma ComponentBehavior: Bound
import QtQuick
import Quickshell
import Quickshell.Io

// Connection to the nixarchy-meetingai daemon: newline-delimited JSON over a
// unix socket. Each QML entry point (service, overlay, bar widget) makes its
// own Client; the daemon accepts many clients and broadcasts events to all.
Item {
    id: root

    readonly property string socketPath: Quickshell.env("XDG_RUNTIME_DIR") + "/nixarchy-meetingai/daemon.sock"
    readonly property bool connected: sock.connected
    property var state: ({})
    property var settings: ({})
    property bool settingsReady: false   // the first settings of this connection have arrived
    property alias calls: callState
    CallState { id: callState }
    property var profiles: []   // profiles.list rows; refreshProfiles() reloads them
    readonly property bool recording: state.recording === true
    readonly property real textScale: Math.max(0.8, Math.min(1.6, (Number(settings.text_scale) || 100) / 100))   // overlay font multiplier
    readonly property bool reduceMotion: settings.reduce_motion === true
    property alias transcript: lines
    property bool answering: false
    property var suggestions: []   // at most 3, cleared when a new answer starts
    // The live answer (NOW panel). A finished one moves into the transcript when the next starts.
    property var now: ({ turn: -1, question: "", automatic: false, asker: "", provider: "", model: "", body: "" })
    property string lastSpeaker: ""   // last remote speaker, for "who asked"
    property var quote: null             // {line, label}: the transcript line the next question is about (Ask)
    property var lastAsk: null           // the last typed question, for Retry
    property int askSeq: 0               // bumps per ask, so a late reply only settles its own
    property int minTurn: -1             // the highest turn that has started: replies of earlier turns are dropped
    property int staleTurn: -1           // the turn that was streaming when a new question was asked: its late events are dropped
    property bool awaitingStart: false   // a typed question is waiting for its answer.started: late deltas are dropped
    property string providerNotice: ""   // the daemon's one-time provider notice (e.g. the removed Gemini key); Providers shows it, Service notifies
    property bool libraryOpen: false     // set by the overlay: request failures then go to the Library, not the transcript
    signal libraryError(string message)
    signal answerDone()
    property real micLevel: 0     // 0..1, from the daemon's levels events
    property real systemLevel: 0
    property var items: []         // items.list rows of the current meeting (team mode)
    property var series: []        // series.list rows
    property var earlierItem: null // { item, quote, line, meeting } while the "Earlier task?" callout shows
    property var candidates: []    // candidates.list rows (interviewer mode)
    property var cand: null        // candidate.get of the current candidate: { candidate, documents, questions }
    property string consentPrompt: ""   // set while the daemon asks for "recording is announced"
    property bool consentNew: false     // whether the pending consent prompt was for a fresh meeting
    onConsentPromptChanged: if (consentPrompt === "") consentNew = false
    property var voice: ({ enrolled: false, model: "", created: 0, paused: false })
    property bool voiceEnrolling: false
    property string voiceError: ""
    property string exportPromptMeeting: ""   // set once per session when the daemon emits export.folder_needed
    property bool exportPromptAnswered: false
    signal notesUpdated(var meeting)
    signal notesTyped(var meeting)   // notes.typed.changed (#128)
    signal retranscribeProgress(var meeting, int done, int total)   // retranscribe.progress (#131)
    signal retranscribeDone(var meeting, string error, string notice)   // retranscribe.done (#131)
    signal recipesChanged()          // recipes.changed (#129)
    signal itemsChangedFor(var meeting)      // every items.updated, for the Library's selected meeting (#133)
    signal speakerRenamedFor(var meeting)    // every speakers.renamed (#133)
    signal levels(real mic, real system)   // every levels sample, repeats included, for the compact meters (#159)
    signal briefReady(var start, string key)   // brief.ready (#130): a calendar meeting is about to start
    signal notesReady(var meeting, var local)   // a meeting's end-of-meeting notes saved; local may be undefined
    // Copy buttons and the notes-ready notification write the clipboard only here.
    function copy(text) { Quickshell.clipboardText = String(text); }
    // Save the finished follow-up email of `turn` as a Gmail draft (#154); `done(ok, text)`.
    function gmailDraft(turn, done) {
        root.send("gmail.draft", { turn: turn }, function(r) {
            if (!r.ok) done(false, String(r.error || "Gmail draft not saved"));
            else done(true, r.data && r.data.to > 0 ? "Saved as a Gmail draft to " + r.data.to + " people" : "Saved as a Gmail draft with no recipients");
        });
    }
    signal notesProcessing(var meeting, bool processing)
    signal meetingError(string meeting, string message)
    signal exportDone(var meeting, string path)
    signal meetingDiscardable(var meeting)   // a finished session that looks like it was not a meeting; the id only
    signal providersChanged()
    signal voiceCommand(string kind, string line, string meeting)
    signal fallbackUsed(string work, string provider, string model, string failed, string reason)
    property var watchAlert: null
    signal lineRequested(string id)   // Transcript scrolls to the row and flashes it
    property bool viewingPast: false  // the rows are a window around a searched line: live lines are counted, not shown
    property int pastNew: 0
    // {meeting, id}: jump once the restore's state event names that meeting (its lines are replayed by then)
    property var pendingJump: null
    readonly property string currentMeeting: String(state.meeting || "")
    // While an item's text is being edited a refresh waits, so typing is not lost.
    property bool itemEditing: false
    property var pendingItems: null
    function setItems(list) { if (root.itemEditing) root.pendingItems = list; else root.items = list; }
    onItemEditingChanged: { if (!itemEditing && pendingItems !== null) { root.items = pendingItems; pendingItems = null; } }
    onCurrentMeetingChanged: { root.earlierItem = null; root.pendingItems = null; root.watchAlert = null; if (currentMeeting === "") root.items = []; else root.refreshItems(currentMeeting); }
    readonly property string currentCandidate: String(state.candidate || "")
    property string viewId: ""      // a candidate opened in the Library for viewing or deletion, without selecting it
    readonly property string shownCandidate: viewId !== "" ? viewId : currentCandidate
    onCurrentCandidateChanged: { root.viewId = ""; root.refreshCand(); }

    readonly property int maxLines: 500
    property int seq: 0
    property var pending: ({})
    property int delay: 500

    ListModel { id: lines; dynamicRoles: true }

    // The reply goes to cb({ok, data, error}); cb may be omitted.
    function send(cmd, args, cb) {
        if (!sock.connected) {
            var down = { ok: false, error: "daemon not running" };
            if (cb) cb(down); else root.failed(down);
            return;
        }
        root.seq += 1;
        root.pending[root.seq] = cb || null;
        sock.write(JSON.stringify({ id: root.seq, cmd: cmd, args: args || {}, origin: "shell" }) + "\n");
        sock.flush();
    }

    function refresh() {
        root.send("state.get", {}, function(r) { if (r.ok) root.state = r.data || {}; });
        root.send("settings.get", {}, function(r) { if (r.ok) { root.settings = r.data || {}; root.settingsReady = true; } });
        root.refreshVoice();
        root.refreshProfiles();
        root.refreshSeries();
        root.refreshCandidates();
    }

    function refreshVoice() {
        root.send("voice.status", {}, function(r) { if (r.ok && r.data) root.voice = r.data; });
    }

    function enrollVoice() {
        if (root.voiceEnrolling) return;
        root.voiceEnrolling = true;
        root.voiceError = "";
        root.send("voice.enroll", {}, function(r) {
            root.voiceEnrolling = false;
            if (!r.ok) root.voiceError = String(r.error || "enrollment failed");
            root.refreshVoice();
        });
    }

    function deleteVoice() {
        root.voiceError = "";
        root.send("voice.delete", {}, function(r) {
            if (!r.ok) root.voiceError = String(r.error || "request failed");
            else root.voice = Object.assign({}, root.voice, { enrolled: false, model: "", created: 0 });
            root.refreshVoice();
        });
    }

    function setVoicePaused(paused) {
        if (root.isLocked("voice_check_paused")) return;
        root.voice = Object.assign({}, root.voice, { paused: paused });
        root.setSetting("voice_check_paused", paused);
    }

    function refreshSeries() {
        root.send("series.list", {}, function(r) { if (r.ok) root.series = r.data || []; });
    }

    function refreshCandidates() {
        root.send("candidates.list", {}, function(r) { if (r.ok) root.candidates = r.data || []; });
    }

    function refreshCand() {
        // Not shownCandidate: inside onCurrentCandidateChanged that binding can still hold the old value.
        var id = root.viewId !== "" ? root.viewId : root.currentCandidate;
        if (id === "") { root.cand = null; return; }
        root.send("candidate.get", { id: id }, function(r) { if (r.ok) root.cand = r.data; else if (id === root.viewId) { root.viewId = ""; root.refreshCand(); } });
    }

    function viewCandidate(id) { root.viewId = id; root.refreshCand(); }

    // Optimistic: the daemon's questions.updated refetch settles it.
    function updateQuestion(id, fields) {
        if (root.cand) root.cand = Object.assign({}, root.cand, { questions: root.cand.questions.map(function(q) { return q.id === id ? Object.assign({}, q, fields) : q; }) });
        root.send("questions.update", Object.assign({ id: id }, fields));
    }

    // consent_required opens the banner; local_only becomes an error row in the transcript.
    function startRecording(consent, forceNew) {
        var useNew = forceNew === true || (consent === true && root.consentNew);
        var args = consent ? { consent: true } : {};
        if (useNew || callState.call === "call") {   // a call on: a fresh meeting named after it
            args.new = true;
            if (callState.call === "call" && callState.title) args.title = callState.title;
        }
        root.send("record.start", args, function(r) {
            var e = String(r.error || "");
            if (r.ok) { root.consentNew = false; root.consentPrompt = ""; }
            else if (e.indexOf("consent_required: ") === 0) { root.consentNew = useNew; root.consentPrompt = e.slice(18); }
            else if (e.indexOf("local_only: ") === 0) { root.consentNew = false; root.consentPrompt = ""; root.addRow("error", "", e.slice(12), false); }
            else { root.consentNew = false; root.failed(r); }
        });
    }

    function plainError(e) {   // the daemon's error without its machine prefix
        e = String(e || "");
        if (e.indexOf("consent_required: ") === 0) return e.slice(18);
        if (e.indexOf("local_only: ") === 0) return e.slice(12);
        return e;
    }

    // A filed item's link opens outside the app; tests replace the opener (#133).
    property var opener: function(url) { Qt.openUrlExternally(url); }
    function openLink(url) { root.opener(String(url)); }

    function refreshItems(meeting) {
        root.send("items.list", { meeting: meeting }, function(r) { if (r.ok) root.setItems(r.data || []); });
    }

    // Optimistic: the daemon's items.updated refetch settles it.
    function updateItem(id, fields) {
        root.setItems((root.pendingItems || root.items).map(function(i) { return i.id === id ? Object.assign({}, i, fields) : i; }));
        root.send("items.update", Object.assign({ id: id }, fields));
    }

    function refreshProfiles() {
        root.send("profiles.list", {}, function(r) { if (r.ok) root.profiles = r.data || []; });
    }

    // Fixed by programs.nixarchy-meetingai.settings.enforce: shown disabled, never sent.
    function isLocked(key) { return (root.settings.locked || []).indexOf(key) >= 0; }
    function lockedLabel(key, label) { return root.isLocked(key) ? label + " (Set in Nix)" : label; }

    function setSetting(key, value, cb) {
        if (root.isLocked(key)) return;
        if (cb) {
            root.send("settings.set", { key: key, value: value }, function(r) {
                if (r.ok) {
                    var next = Object.assign({}, root.settings);
                    next[key] = value;
                    root.settings = next;
                }
                cb(r);
            });
            return;
        }
        var next = Object.assign({}, root.settings);
        next[key] = value;
        root.settings = next;
        root.send("settings.set", { key: key, value: value });
    }

    function ask(text, attachments, screenshot, noContext, line, app) {
        root.askSeq++;
        root.lastAsk = { text: text, attachments: attachments || [], screenshot: screenshot === true, noContext: noContext === true, line: String(line || ""), app: app === true };
        root.archiveNow();
        root.staleTurn = root.now.turn;
        root.awaitingStart = true;
        root.answering = true;
        root.suggestions = [];
        // NOW shows the question and the waiting bar at once; answer.started fills in the rest
        root.now = { turn: -1, question: text, automatic: false, asker: "You", provider: "", model: "", body: "", error: "" };
        root.send("chat.send", { text: text, attachments: root.lastAsk.attachments, screenshot: root.lastAsk.screenshot, no_context: root.lastAsk.noContext, line: root.lastAsk.line !== "" ? root.lastAsk.line : undefined, app_request: root.lastAsk.app ? true : undefined }, function(r) { if (!r.ok) root.answerFailed(String(r.error || "request failed")); });
    }
    // A question the daemon builds (a recipe, catch-up): NOW shows `label` until answer.started, and a failure stays in NOW with Retry.
    function askCommand(cmd, args, label) {
        root.lastAsk = { cmd: cmd, args: args, text: label };
        const seq = ++root.askSeq;
        root.archiveNow();
        root.staleTurn = root.now.turn;
        root.awaitingStart = true;
        root.answering = true;
        root.suggestions = [];
        root.now = { turn: -1, question: label, automatic: false, asker: "You", provider: "", model: "", body: "", error: "" };
        root.send(cmd, args, function(r) {
            if (!r.ok) root.answerFailed(String(r.error || "request failed"));
            // Cancelled before it started (another client cancelled): stop waiting, unless a newer ask is pending.
            else if (r.data && r.data.cancelled && root.askSeq === seq && root.awaitingStart) { root.awaitingStart = false; root.answering = false; }
        });
    }
    function retry() {
        if (!root.lastAsk) return;
        if (root.lastAsk.cmd) root.askCommand(root.lastAsk.cmd, root.lastAsk.args, root.lastAsk.text);
        else root.ask(root.lastAsk.text, root.lastAsk.attachments, root.lastAsk.screenshot, root.lastAsk.noContext, root.lastAsk.line, root.lastAsk.app);
    }
    // A failed answer stays in NOW, with Retry, instead of becoming a line in the transcript.
    function answerFailed(message) {
        root.awaitingStart = false;
        root.answering = false;
        root.now = Object.assign({}, root.now, { error: message !== "" ? message : "The answer failed." });
    }

    // Everything the daemon's current session owns; also what a lost connection leaves behind.
    function resetSession() {
        lines.clear();
        root.quote = null;
        root.viewingPast = false; root.pastNew = 0;
        root.staleTurn = -1;
        root.minTurn = -1;
        root.awaitingStart = false;
        root.answering = false; root.suggestions = []; root.itemEditing = false; root.pendingItems = null; root.items = []; root.earlierItem = null; root.consentPrompt = ""; root.consentNew = false;
        root.micLevel = 0; root.systemLevel = 0;
        root.now = ({ turn: -1, question: "", automatic: false, asker: "", provider: "", model: "", body: "", error: "" });
    }

    // The daemon replays nothing to a client that connects (or reconnects): ask it for the stored
    // transcript and the current answer. now.turn is -2 (unknown) while an answer is still streaming:
    // the next delta says which turn it is. Pages of 500 lines; the cap keeps the newest.
    function rebuild() {
        root.viewingPast = false; root.pastNew = 0;
        var page = function(after, first) {
            root.send("transcript.get", { after_line: after, limit: root.maxLines }, function(r) {
                var rows = r.ok && r.data ? r.data.lines : undefined;
                if (!Array.isArray(rows)) return;
                if (first) lines.clear();
                root.addServerRows(rows);
                if (rows.length >= root.maxLines) page(rows[rows.length - 1].line, false);
            });
        };
        page(0, true);
        root.send("now.get", {}, function(r) {
            if (!r.ok || !r.data || r.data.status === undefined) return;
            var n = r.data, live = n.status === "writing" || n.status === "loading";
            root.answering = live;
            root.suggestions = (n.suggestions || []).slice(0, 3).map(String);
            if (n.answer === "" && n.question === "") return;
            root.now = { turn: live ? -2 : n.turn, question: String(n.question || ""), automatic: false, asker: "You", provider: String(n.provider || ""), model: String(n.model || ""), body: String(n.answer || ""), error: "", sources: JSON.stringify(n.sources || []), citeMax: Number(n.cite_max) || 0, citeNotes: Number(n.cite_notes) || 0, draftable: !live && n.draftable === true };
        });
    }

    // transcript.get rows, as stored
    function addServerRows(rows) {
        for (var i = 0; i < rows.length; i++) {
            if (rows[i].who === "system" && rows[i].speaker) root.lastSpeaker = String(rows[i].speaker);
            root.addRow(String(rows[i].who), String(rows[i].speaker || ""), String(rows[i].text), false, -1, rows[i].t0, rows[i].t1, { lineId: rows[i].id, speakerKey: rows[i].speaker_key, edited: rows[i].edited, heard: rows[i].heard, bookmarked: rows[i].bookmarked, shortened: rows[i].shortened });
        }
    }

    // Jump to a line: in the loaded rows, or in a window of 200 rows around it.
    function openLine(id) {
        for (var i = 0; i < lines.count; i++) if (lines.get(i).lineId === id) { root.lineRequested(id); return; }
        var m = root.currentMeeting;
        root.send("transcript.get", { around: id, limit: 200 }, function(r) {
            var rows = r.ok && r.data ? r.data.lines : undefined;
            if (!Array.isArray(rows) || root.currentMeeting !== m) return;
            lines.clear();
            root.addServerRows(rows);
            root.viewingPast = true;
            root.pastNew = 0;
            Qt.callLater(function() { root.lineRequested(id); });   // after the list has seen the new rows
        });
    }

    function backToLatest() { root.viewingPast = false; root.pastNew = 0; root.rebuild(); }

    function fmtClock(ms) { const d = new Date(Number(ms)); return String(d.getHours()).padStart(2, "0") + ":" + String(d.getMinutes()).padStart(2, "0"); }   // a wall-clock time, HH:MM
    function fmtTime(t) {
        var s = Math.max(0, Math.floor(Number(t) || 0)), h = Math.floor(s / 3600), m = Math.floor(s % 3600 / 60), sec = s % 60;
        return (h > 0 ? h + ":" + (m < 10 ? "0" : "") : "") + m + ":" + (sec < 10 ? "0" : "") + sec;
    }

    // Removes the " [k]" / " [Nk]" markers the daemon offered (k within the counts), except in code.
    function stripCites(text, max, notes) {
        var t = String(text);
        if (!(max > 0 || notes > 0)) return t;
        return t.split(/(```[\s\S]*?(?:```|$)|`[^`\n]*`)/).map(function(p, i) {
            return i % 2 ? p : p.replace(/ ?\[(N?)(\d{1,2})\](?!\()/g, function(m, n, k) { return Number(k) >= 1 && Number(k) <= (n ? notes : max) ? "" : m; });
        }).join("");
    }

    function archiveNow() {
        if (root.now.body !== "") root.addRow("answer", "", root.now.body, false, root.now.turn, undefined, undefined, { sources: root.now.sources, citeMax: root.now.citeMax, citeNotes: root.now.citeNotes, changedAfter: root.now.changedAfter === true });
    }

    function pushLine(ev, partial) {
        if (!partial && ev.who === "system" && ev.speaker) root.lastSpeaker = String(ev.speaker);
        if (root.viewingPast) { if (!partial) root.pastNew++; return; }
        for (var i = lines.count - 1; i >= 0 && i >= lines.count - 4; i--) {
            if (lines.get(i).partial && (lines.get(i).who === ev.who || (ev.who === "room" && lines.get(i).who === "mic"))) {
                lines.remove(i);
                break;
            }
        }
        root.addRow(String(ev.who || ""), String(ev.speaker || ""), String(ev.text || ""), partial, -1, ev.t0, ev.t1, { lineId: ev.id, speakerKey: ev.speaker_key, edited: ev.edited, heard: ev.heard, bookmarked: ev.bookmarked, shortened: ev.shortened });
    }

    // Answers and errors share the transcript model: one virtualized list.
    // x: optional lineId, speakerKey (remote rows), edited, heard, bookmarked, shortened (lines), and sources (JSON string), citeMax, citeNotes (answers)
    function addRow(who, speaker, body, partial, turn, t0, t1, x) {
        x = x || {};
        lines.append({ who: who, speaker: speaker, body: body, partial: partial, turn: turn === undefined ? -1 : turn, t0: t0 === undefined ? -1 : Number(t0), t1: t1 === undefined ? -1 : Number(t1),
            lineId: String(x.lineId || ""), speakerKey: String(x.speakerKey || ""), sources: String(x.sources || ""), citeMax: Number(x.citeMax) || 0, citeNotes: Number(x.citeNotes) || 0, changedAfter: x.changedAfter === true,
            edited: x.edited === true, heard: String(x.heard || ""), bookmarked: x.bookmarked === true, shortened: x.shortened === true, flash: false });
        while (lines.count > root.maxLines) lines.remove(0);
    }

    function onEvent(ev) {
        // the tail of a turn that was superseded by a new question must not touch the new one
        if (ev.turn !== undefined && ev.turn === root.staleTurn && (ev.event === "answer.delta" || ev.event === "answer.done" || ev.event === "answer.error")) return;
        if (ev.turn !== undefined && ev.turn < root.minTurn && (ev.event === "answer.delta" || ev.event === "answer.done" || ev.event === "answer.error")) return;
        switch (ev.event) {
        case "settings": root.settings = ev.settings || ({}); root.settingsReady = true; if (root.settings.voice_check_paused !== undefined) root.voice = Object.assign({}, root.voice, { paused: root.settings.voice_check_paused === true }); break;
        case "session.reset": root.resetSession(); root.watchAlert = null; root.state = Object.assign({}, root.state, { capture: false }); break;
        case "history":
            lines.clear();   // a reconnect replays the history: it replaces the transcript, it does not add to it
            for (var h = 0; h < (ev.rows || []).length; h++) {
                var hr = ev.rows[h];
                root.addRow(hr.who === "question" ? "asked" : String(hr.who), "", String(hr.text), false, -1, undefined, undefined, hr.sources ? { sources: JSON.stringify(hr.sources), citeMax: hr.cite_max, citeNotes: hr.cite_notes } : undefined);
            }
            break;
        case "state":
            root.state = Object.assign({}, root.state, ev);
            if (ev.recording === false) { root.micLevel = 0; root.systemLevel = 0; }
            if (root.pendingJump && root.currentMeeting === root.pendingJump.meeting) { var jump = root.pendingJump.id; root.pendingJump = null; root.openLine(jump); }
            break;
        case "levels": root.micLevel = Number(ev.mic) || 0; root.systemLevel = Number(ev.system) || 0; root.levels(root.micLevel, root.systemLevel); break;
        case "transcript.partial": root.pushLine(ev, true); break;
        case "transcript.final": root.pushLine(ev, false); break;
        case "transcript.relabel":
            if (String(ev.meeting || "") !== root.currentMeeting) break;
            for (var r = lines.count - 1; r >= 0; r--) {
                var row = lines.get(r);
                if (row.who === "mic" && row.t0 === Number(ev.t0) && row.t1 === Number(ev.t1)) {
                    lines.setProperty(r, "who", String(ev.who || "room"));
                    break;
                }
            }
            break;
        case "answer.started":
            root.awaitingStart = false;
            root.minTurn = Math.max(root.minTurn, ev.turn);
            root.archiveNow();
            if (ev.automatic !== true && String(ev.question || "") !== "") root.addRow("asked", "", String(ev.question), false);
            root.suggestions = [];
            root.answering = true;
            root.now = { turn: ev.turn, question: String(ev.question || ""), automatic: ev.automatic === true, asker: ev.automatic === true ? (root.lastSpeaker || "Them") : "You", provider: String(ev.provider || ""), model: String(ev.model || ""), body: "", sources: "", citeMax: Number(ev.cite_max) || 0, citeNotes: Number(ev.cite_notes) || 0 };
            break;
        case "answer.sources":   // -2: rebuilt mid-answer, and the stream may have ended with no delta to say which turn
            if (ev.turn === root.now.turn || (root.now.turn === -2 && !root.awaitingStart)) root.now = Object.assign({}, root.now, { turn: ev.turn, sources: JSON.stringify(ev.sources || []) });
            break;
        case "answer.delta":
            if (root.awaitingStart && (root.now.turn === -1 || root.now.turn === -2)) break;
            root.answering = true;
            if (root.now.turn === -2) root.now = Object.assign({}, root.now, { turn: ev.turn });
            if (root.now.turn !== ev.turn) { root.archiveNow(); root.now = { turn: ev.turn, question: "", automatic: true, asker: root.lastSpeaker || "Them", provider: "", model: "", body: "" }; }
            root.now = Object.assign({}, root.now, { body: root.now.body + (ev.text || ""), provider: String(ev.provider || root.now.provider), model: String(ev.model || root.now.model) });
            break;
        case "answer.done":
            root.answering = false; root.answerDone();
            if (ev.provider) root.now = Object.assign({}, root.now, { provider: String(ev.provider), model: String(ev.model || root.now.model) });
            root.now = Object.assign({}, root.now, { draftable: ev.draftable === true });   // a finished follow-up email (#154)
            break;
        case "answer.error": if (ev.turn === undefined || ev.turn === root.now.turn || root.now.turn === -2) root.answerFailed(String(ev.message || ev.error || "")); break;
        case "suggestion": if (ev.turn === root.now.turn) root.suggestions = root.suggestions.concat([String(ev.text)]).slice(0, 3); break;
        case "speakers.renamed": root.speakerRenamed(ev); root.speakerRenamedFor(ev.meeting); break;
        case "profiles.indexed": root.refreshProfiles(); break;   // a project folder scan finished (#180)
        case "transcript.edited":
            for (var e = 0; e < lines.count; e++) {
                if (lines.get(e).who === "answer") lines.setProperty(e, "changedAfter", true);
                if (lines.get(e).lineId !== ev.id) continue;
                lines.setProperty(e, "body", String(ev.text));
                lines.setProperty(e, "edited", ev.edited === true);
                lines.setProperty(e, "heard", String(ev.heard || ""));
            }
            if (root.now.body !== "") root.now = Object.assign({}, root.now, { changedAfter: true });
            break;
        case "transcript.bookmarked":
            for (var b = 0; b < lines.count; b++) if (lines.get(b).lineId === ev.id) lines.setProperty(b, "bookmarked", ev.on === true);
            break;
        case "notice": if (ev.kind === "providers") root.providerNotice = String(ev.text || ""); else root.addRow("notice", "", String(ev.text || ""), false); break;
        case "items.updated": if (ev.meeting === root.state.meeting) root.refreshItems(ev.meeting); root.itemsChangedFor(ev.meeting); break;
        case "earlier_item": if (ev.meeting === root.state.meeting) root.earlierItem = { item: ev.item || ({}), quote: String(ev.quote || ""), line: ev.line, meeting: ev.meeting, new_item: ev.new_item }; break;
        case "questions.updated": if (ev.candidate === root.shownCandidate) root.refreshCand(); break;
        case "notes.attempt_started":
        case "notes.updated":
            root.notesUpdated(ev.meeting);
            if (ev.final === true && ev.status === "ready") root.notesReady(ev.meeting, ev.local);
            break;
        case "notes.typed.changed": root.notesTyped(ev.meeting); break;
        case "retranscribe.progress": root.retranscribeProgress(ev.meeting, Number(ev.done || 0), Number(ev.total || 0)); break;
        case "retranscribe.done": root.retranscribeDone(ev.meeting, String(ev.error || ""), String(ev.notice || "")); root.notesUpdated(ev.meeting); break;
        case "recipes.changed": root.recipesChanged(); break;
        case "brief.ready": root.briefReady(ev.start, String(ev.key || "")); break;
        case "notes.processing": root.notesProcessing(ev.meeting, ev.processing === true); break;
        case "export.folder_needed":
            if (!root.exportPromptAnswered && !root.isLocked("export_folder")) root.exportPromptMeeting = String(ev.meeting || "");
            break;
        case "meeting.discardable": root.meetingDiscardable(ev.meeting); break;
        case "export.done": root.exportDone(ev.meeting, String(ev.path || "")); break;
        case "providers.changed": root.providersChanged(); break;
        case "voice.command":
            if (String(ev.meeting || "") !== root.currentMeeting) break;
            root.voiceCommand(String(ev.kind || ""), String(ev.line || ""), String(ev.meeting || ""));
            break;
        case "watch.alert":
            root.watchAlert = { line: String(ev.line || ""), severity: String(ev.severity || "info"), message: String(ev.message || ""), suggestion: String(ev.suggestion || "") };
            break;
        case "fallback.used":
            root.fallbackUsed(String(ev.work || ""), String(ev.provider || ""), String(ev.model || ""), String(ev.failed || ""), String(ev.reason || ""));
            break;
        case "error":
            var meeting = String(ev.meeting || "");
            var message = String(ev.message || "");
            if (meeting !== "") root.meetingError(meeting, message);
            if (meeting === "" || meeting === root.currentMeeting) root.addRow("error", "", message, false);
            break;
        }
    }

    function speakerRenamed(ev) {
        if (String(ev.meeting || "") !== root.currentMeeting) return;
        var key = String(ev.key), name = String(ev.name || ""), old = null;
        if (name === "") name = key === "them" ? "" : "Speaker " + (Number(key) + 1);   // the daemon's own default label
        for (var i = 0; i < lines.count; i++) {
            var row = lines.get(i);
            if (row.who === "answer") lines.setProperty(i, "changedAfter", true);
            if (row.who !== "system" || row.speakerKey !== key) continue;
            if (old === null) old = row.speaker;
            lines.setProperty(i, "speaker", name);
        }
        if (old !== null && root.lastSpeaker === old) root.lastSpeaker = name;
        if (old !== null && root.now.asker === old) root.now = Object.assign({}, root.now, { asker: name });
        if (root.now.body !== "") root.now = Object.assign({}, root.now, { changedAfter: true });   // the answer in Now predates the rename too
    }

    function failed(msg) {
        root.answering = false;
        if (root.libraryOpen) root.libraryError(String(msg.error || "request failed"));
        else root.addRow("error", "", String(msg.error || "request failed"), false);
    }

    function onLine(data) {
        var msg;
        try { msg = JSON.parse(data); } catch (e) { return; }
        if (msg.event !== undefined) { root.onEvent(msg); return; }
        if (!(msg.id in root.pending)) return;
        var cb = root.pending[msg.id];
        delete root.pending[msg.id];
        // A caller with a callback shows its own error; otherwise surface it here.
        if (cb) cb(msg); else if (msg.ok === false) root.failed(msg);
    }

    Socket {
        id: sock
        path: root.socketPath
        parser: SplitParser {
            splitMarker: "\n"
            onRead: function(data) { root.onLine(data); }
        }
        onConnectionStateChanged: {
            if (connected) {
                root.delay = 500;
                retry.stop();
                root.refresh();
                root.rebuild();
            } else {
                var p = root.pending;
                root.pending = ({});
                root.state = ({});
                root.settingsReady = false;
                root.resetSession();
                // after the reset, so an answer that was in flight leaves its error (and Retry) in NOW
                for (var id in p) if (typeof p[id] === "function") p[id]({ ok: false, error: "disconnected" });
                retry.interval = root.delay;
                root.delay = Math.min(5000, root.delay * 2);
                retry.restart();
            }
        }
    }

    Timer {
        id: retry
        onTriggered: {
            sock.connected = false;
            sock.connected = true;
        }
    }

    function formatDeleteOutcome(data, trackedPath, usedToken) {
        if (!usedToken)
            return trackedPath !== "" ? ("Deleted from database. Export kept at " + trackedPath + ".") : "";
        var cleanup = (data && data.cleanup) || {};
        var removed = Array.isArray(cleanup.removed) ? cleanup.removed : [];
        var absent = Array.isArray(cleanup.absent) ? cleanup.absent : [];
        var retained = Array.isArray(cleanup.retained) ? cleanup.retained : [];
        var removedCount = removed.length;
        var outPath = (data && data.path) ? String(data.path) : trackedPath;
        var text = "Deleted" + (outPath !== "" ? " (" + outPath + ")" : "") + ": " + removedCount + " export file" + (removedCount === 1 ? "" : "s") + " removed";
        if (absent.length > 0)
            text += ". Already absent: " + absent.length;
        if (retained.length > 0)
            text += ". Kept " + retained.length + " edited or legacy file" + (retained.length === 1 ? "" : "s") + ": " + retained.join(", ");
        return text + ".";
    }

    function deleteWithPreview(opts) {
        root.send(opts.previewCmd, { id: opts.id }, function(pr) {
            if (!pr.ok) {
                if (opts.onPreviewError) opts.onPreviewError(root.plainError(pr.error || "request failed"));
                return;
            }
            var pd = pr.data || {};
            var path = pd.path ? String(pd.path) : "";
            var token = pd.token ? String(pd.token) : "";
            var previewErr = pd.cleanup_error ? String(pd.cleanup_error) : "";
            var msg = opts.baseMessage;
            if (path !== "")
                msg += "\n\nTracked local export: " + path + "\nManually moved, earlier, or synced copies are not removed.";
            var runDelete = function(useToken, done) {
                var args = { id: opts.id };
                if (useToken && token !== "") args.token = token;
                // A discard keeps its intent through the dialog, so the daemon rechecks the rule.
                if (opts.discard) args.exports = useToken && token !== "" ? "delete" : "keep";
                root.send(opts.deleteCmd, args, function(r) {
                    var deleted = r.ok && (!r.data || r.data.deleted !== false);
                    if (!deleted) {
                        var err = !r.ok ? root.plainError(r.error || "Delete failed.") : String((r.data && r.data.cleanup_error) || "Delete failed.");
                        var retained = (r.data && r.data.cleanup && Array.isArray(r.data.cleanup.retained)) ? r.data.cleanup.retained : [];
                        var detail = err + (retained.length > 0 ? " Kept: " + retained.join(", ") + "." : "");
                        if (opts.onError) opts.onError(detail);
                        done(false, detail, useToken);
                        return;
                    }
                    var outcome = root.formatDeleteOutcome(r.data, path, useToken && token !== "");
                    done(true);
                    if (opts.onSuccess) opts.onSuccess(outcome);
                });
            };
            opts.confirmRequested(msg, "Delete", function(done) { runDelete(false, done); }, {
                async: true,
                detail: previewErr !== "" ? ("Export cleanup unavailable: " + previewErr) : "",
                altText: token !== "" ? "Delete + export" : "",
                alt: token !== "" ? function(done) { runDelete(true, done); } : null
            });
        });
    }

    Component.onCompleted: sock.connected = true
}
