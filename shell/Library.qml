pragma ComponentBehavior: Bound
// qmllint disable missing-property
// ^ qs.Commons / qs.Ui expose nested QtObjects (Style.spacing, Color.popups) the linter cannot type
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Restore / Profiles / Prompts / Providers / Settings. One search field asks
// the daemon (settings.search) and also filters the lists on the other tabs.
Item {
    id: root

    required property var client
    required property var theme
    property string tab: "restore"
    property string query: ""
    property var sessions: []
    readonly property var profiles: client.profiles
    property string selName: ""   // the profile being edited
    property var providers: []
    readonly property var labelOverrides: ({ "mcp_allow_record": "Let AI agents start recording", "mcp_allow_write": "Let AI agents change items and speaker names", "gmail_drafts": "Offer to save follow-up emails as Gmail drafts", "capture_exclude_apps": "Leave out these apps' audio", "keep_audio": "Keep meeting audio for a short time (encrypted) to transcribe again — about 230 MB per hour", "audio_keep_hours": "Hours to keep meeting audio", "parakeet_hotwords": "Help local transcription spell the meeting's names (from the next recording)", "research_tools": "Research tools (Claude Code only): look things up in the profile's project folder, your skills and the MCP tools listed below", "research_allowed": "MCP tools research may use, as server/tool, comma separated (allow read-only tools only)" })   // the daemon derives labels from keys
    property var found: []        // settings.search results: { key, label, value }
    property string promptMode: "general"
    property string notes: ""
    property bool notesCaptureInterrupted: false   // notes.get: meeting capture ended without a normal stop
    property bool notesStale: false
    property bool notesDiscardable: false   // notes.get: the daemon would discard this meeting right now
    property string recapStatus: ""
    property string recapError: ""
    property int notesRequest: 0
    // series.suggest for the selected meeting: its series, or an offer to make or join one.
    property var seriesInfo: null
    property var seriesOffer: null
    property int seriesRequest: 0
    property bool seriesHidden: false   // "Not now": until the meeting is opened again
    property bool seriesBackfill: true
    property string seriesError: ""
    property bool notesProcessing: false   // notes.get / notes.processing: background recap/export in flight
    property var notesChunks: []      // notes.get chunks: the timeline
    property var notesTyped: []       // notes.get typed: the user's own notes {id, t, text} (#128)
    property bool notesEdited: false      // notes.get edited: the owner changed the final notes (#151)
    property bool notesCanRevert: false   // notes.get can_restore_generated
    property bool notesCanUndo: false     // notes.get can_undo: a regenerate replaced an edit
    property bool notesSplit: false   // notes.get: split from a longer recording at a calendar boundary (#112)
    property var notesAudio: ({ kept: false })   // notes.get audio: kept audio for Transcribe again (#131)
    property string retranscribeStatus: ""   // progress or the result of Transcribe again, for the shown meeting
    property string editingMeeting: ""    // the meeting whose notes are being edited; a draft belongs to it
    property string editOriginal: ""      // the text the edit started from, to tell a changed draft
    property bool notesSaving: false      // a Save is on its way; the editor waits for its reply
    property string typedError: ""
    property var meetingItems: []     // items.list of the selected meeting
    readonly property var minorItems: meetingItems.filter(function(i) { return i.minor === true; })
    property bool minorOpen: false    // the "Mentioned (n)" group of minor actions
    property var meetingBookmarks: [] // bookmarks.list of the selected meeting
    property var meetingSpeakerStats: [] // meetings.speaker_stats of the selected meeting
    property string statsLoadedFor: ""
    property double lastStatsAt: 0
    property var meetingShots: []     // screenshots.list of the selected meeting (no image data)
    property string shotOpen: ""      // the screenshot being previewed
    property string shotData: ""      // its base64 image
    property string selectedId: ""
    property string notesPhase: ""
    readonly property var selectedSession: root.sessions.find(function(row) { return row.kind === "meeting" && String(row.id) === root.selectedId; }) || null
    readonly property bool selectedHasLines: (root.selectedSession && Number(root.selectedSession.line_count) > 0) || root.notesChunks.length > 0
    readonly property string notesBannerText: {
        if (root.notesPhase !== "ready" && root.notesPhase !== "empty") return "";
        if (root.notesCaptureInterrupted) return root.selectedHasLines ? "Recording was interrupted. Saved transcript lines are available." : "Recording was interrupted before any transcript lines were saved.";
        if (root.notesStale) return "These notes may be out of date.";
        return "";
    }
    property string menuFor: ""
    property var lineHits: []         // transcript.search rows for the query
    // Ask across meetings (#132): one question at a time; a reply whose seq is stale is dropped.
    property bool asking: false
    property int askSeq: 0
    property var askCard: null        // {question, answer, sources, searched, provider, cloud, error}
    property bool askSeries: false    // scope: the selected meeting's series instead of all meetings
    property string linesDoneFor: ""
    signal closeRequested()
    signal pickerShown(string name, bool shown)   // a file picker opened or closed (#162)
    readonly property bool wideNotes: root.width >= Style.space(760) * theme.ts
    property bool narrowNotes: false
    onWideNotesChanged: { if (wideNotes) narrowNotes = false; }   // narrowing again keeps the list until a meeting is chosen
    // Unix ms for sorting and showing: a chat's last activity, a meeting's start (SQLite UTC text). 0 if unknown.
    function when(s) {
        if (s.kind === "chat") return Number(s.updated_at) || 0;
        return s.started_at ? (Date.parse(String(s.started_at).replace(" ", "T") + "Z") || 0) : 0;
    }
    property var notesMeeting: null
    property string exportStatus: ""
    property var exportAfterPick: null
    property string modelsText: ""
    property string modelsFor: ""   // the provider the Models button asked about; a reply for another one is stale
    property var status: ({})        // providers.status rows by id: ready / not installed / not logged in / no key, with the login command
    readonly property var stateLabels: ({ ready: "ready", not_installed: "not installed", not_logged_in: "not logged in", no_key: "no key" })
    property var presets: []        // presets.list rows
    property string provMode: ""    // "" | "presets" | "form"
    property string editId: ""      // custom provider id being edited, or "" when adding from a preset
    property string formPreset: ""
    // The key field shows unless the endpoint, as typed, is a localhost http URL.
    readonly property bool formNeedsKey: !/^http:\/\/(localhost|127\.0\.0\.1|\[::1\])([:\/]|$)/i.test(provEndpoint.text.trim())
    property int formEpoch: 0       // bumped when the form opens or closes; a test reply from an older one is ignored
    property bool testingProvider: false
    property string testMessage: ""
    property Component settingsHeader: null   // controls shown above the Settings list

    readonly property bool iv: client.settings.meeting_mode === "interviewer"
    readonly property var tabs: root.iv ? ["restore", "profiles", "candidate", "prompts", "providers", "settings"] : ["restore", "profiles", "prompts", "providers", "settings"]
    readonly property var promptModes: [{ value: "general", name: "Assist" }, { value: "interview", name: "Interview me" }, { value: "team_meeting", name: "Team" }, { value: "interviewer", name: "Interview someone" }]
    readonly property var promptKinds: [{ value: "answer", name: "Answer" }, { value: "live_answer", name: "Live answer" }, { value: "follow_up", name: "Follow-ups" }, { value: "recap", name: "Recap" }]
    readonly property var kindHelp: ({
        answer: "Used for questions you type: how the model answers you.",
        live_answer: "Used for automatic answers during a call: one sentence to say, then short talking points.",
        follow_up: "Used to suggest the next questions to ask (Ask next).",
        recap: "Used to write the meeting notes when a recording stops."
    })
    readonly property var cur: {
        var m = root.profiles.filter(function(p) { return p.name === root.selName; });
        if (m.length) return m[0];
        m = root.profiles.filter(function(p) { return p.selected; });
        return m.length ? m[0] : (root.profiles.length ? root.profiles[0] : null);
    }
    property var watchRules: []
    property string watchLoadedFor: ""
    property string watchError: ""
    property string watchSaved: ""
    property bool watchReady: false   // the current profile's rules arrived: until then nothing can be edited or saved under its name
    onCurChanged: {
        aboutText.text = cur ? String(cur.personal_context || "") : "";
        briefText.text = cur ? String(cur.meeting_context || "") : "";
        nameField.text = cur ? cur.name : "";
        var n = cur ? cur.name : "";
        if (n !== root.watchLoadedFor) { root.watchLoadedFor = n; root.loadWatchRules(n); }
    }
    function loadWatchRules(name) {
        root.watchError = "";
        root.watchSaved = "";
        root.watchReady = false;
        root.watchRules = [];
        if (!name) return;
        root.client.send("profiles.watch_rules", { name: name }, function(r) {
            if (!root.cur || root.cur.name !== name) return;
            if (!r.ok) { root.watchError = "Could not load watch rules: " + String(r.error || "unknown error"); return; }
            root.watchRules = (r.data || []).map(function(rule) {
                return {
                    words: Array.isArray(rule.words) ? rule.words.join(", ") : String(rule.words || ""),
                    pattern: String(rule.pattern || ""),
                    severity: String(rule.severity || "info"),
                    message: String(rule.message || ""),
                    suggestion: String(rule.suggestion || "")
                };
            });
            root.watchReady = true;
        });
    }
    function updateWatchRule(idx, field, val) {
        // text fields edit in place: a new array rebuilds the Repeater and the field loses focus mid-word
        if (field !== "severity") { root.watchRules[idx][field] = val; return; }
        var next = root.watchRules.slice();
        var item = Object.assign({}, next[idx]);
        item[field] = val;
        next[idx] = item;
        root.watchRules = next;
    }
    function saveWatchRules() {
        if (!root.cur || !root.watchReady) return;
        var name = root.cur.name;
        var payload = root.watchRules.map(function(rule) {
            var words = String(rule.words || "").split(",").map(function(w) { return w.trim(); }).filter(function(w) { return w.length > 0; });
            var obj = {
                words: words,
                severity: String(rule.severity || "info"),
                message: String(rule.message || "")
            };
            if (String(rule.pattern || "") !== "") obj.pattern = String(rule.pattern);
            if (String(rule.suggestion || "").trim() !== "") obj.suggestion = String(rule.suggestion).trim();
            return obj;
        });
        root.client.send("profiles.set_watch_rules", { name: name, rules: payload }, function(r) {
            if (!root.cur || root.cur.name !== name) return;
            if (r.ok) { root.watchError = ""; root.watchSaved = "Saved"; }
            else { root.watchSaved = ""; root.watchError = String(r.error || "Could not save watch rules."); }
        });
    }
    function reload() { root.client.refreshProfiles(); }
    // The project folder row (#180): the path and how far the index got.
    function folderText(p) {
        if (!p || !p.project_folder) return "No folder";
        var s = p.project_folder;
        if (p.error) return s + "  ·  " + p.error;
        if (p.indexing) return s + "  ·  Indexing…";
        if (p.files !== undefined && p.files !== null) return s + "  ·  " + p.files + " files indexed" + (p.partial ? " (partly: the folder is over the limit)" : "");
        return s;
    }
    function setProjectFolder(path) {
        root.client.send("profiles.folder", { name: root.cur.name, path: path }, function(r) { if (!r.ok) root.error = String(r.error); root.reload(); });
    }
    function newProfile() {
        var names = root.profiles.map(function(p) { return p.name; }), n = "New profile", i = 1;
        while (names.indexOf(n) >= 0) n = "New profile " + (++i);
        root.selName = n;
        root.client.send("profiles.save", { name: n, personal_context: "", meeting_context: "" }, function() { root.client.send("profiles.select", { name: n }, root.reload); });
    }
    function saveProfile() {
        if (!cur) return;
        var a = aboutText.text, b = briefText.text;
        root.client.send("profiles.save", { name: cur.name, personal_context: a, meeting_context: b }, root.reload);
        if (cur.selected) { root.client.setSetting("personal_context", a); root.client.setSetting("meeting_context", b); }
    }
    property string promptKind: "answer"
    signal confirmRequested(string message, string label, var yes, var options)
    signal showPromptRequested(string kind, var recipeId)
    function candidateHook(what) { candTab.hook(what); }
    function exportMeeting(id) {
        root.notesMeeting = id;
        var folder = String(root.client.settings.export_folder || "").trim();
        if (folder === "") {
            if (root.client.isLocked("export_folder")) {
                root.exportStatus = "Choose an export folder first.";
                return;
            }
            root.exportAfterPick = id;
            exportFolderDialog.open();
            return;
        }
        root.client.send("meetings.export", { meeting: id }, function(r) {
            if (r.ok && r.data && r.data.path) root.exportStatus = "Exported to " + String(r.data.path);
            else root.exportStatus = String(r.error || "Export failed.");
        });
    }
    function setExportFolder(path) {
        var m = root.exportAfterPick;
        root.exportAfterPick = null;
        root.client.setSetting("export_folder", path);
        root.search();
        if (m !== null) root.exportMeeting(m);
    }

    function esc(t) { return String(t).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;"); }
    // StyledText: everything is escaped first, only the match gets a tag
    function marked(text, q) {
        var t = String(text), i = t.toLowerCase().indexOf(q.toLowerCase());
        return i < 0 ? root.esc(t) : root.esc(t.slice(0, i)) + "<b>" + root.esc(t.slice(i, i + q.length)) + "</b>" + root.esc(t.slice(i + q.length));
    }
    function selectById(id) {
        var row = root.sessions.find(function(s) { return s.kind === "meeting" && String(s.id) === String(id); });
        root.select(row || { id: id, kind: "meeting", title: "" });
    }
    // Editing the final notes (#151). A refresh never touches the draft; leaving it asks first.
    function notesDirty() { return root.editingMeeting !== "" && notesEditor.text !== root.editOriginal; }
    function startEdit() {
        root.editingMeeting = root.selectedId;
        root.editOriginal = root.notes;
        notesEditor.text = root.notes;
        notesEditor.forceActiveFocus();
    }
    function stopEdit() { root.editingMeeting = ""; root.editOriginal = ""; }
    function cancelEdit() {
        if (!root.notesDirty()) { root.stopEdit(); return; }
        root.confirmRequested("Discard your changes to the notes?", "Discard", function() { root.stopEdit(); }, null);
    }
    function saveEdit() {
        var meeting = root.editingMeeting, text = notesEditor.text;
        root.error = "";
        root.notesSaving = true;
        root.client.send("notes.edit", { meeting: meeting, text: text }, function(r) {
            root.notesSaving = false;
            if (r.ok) { if (root.editingMeeting === meeting && notesEditor.text === text) root.stopEdit(); }
            else root.error = String(r.error || "request failed");
        });
    }
    // The meeting is the one shown when the button was pressed, not when a dialog is confirmed.
    function restoreNotes(to, meeting) {
        root.error = "";
        root.client.send("notes.restore", { meeting: meeting, to: to }, function(r) {
            if (!r.ok && root.selectedId === meeting) root.error = String(r.error || "request failed");
        });
    }
    // What Transcribe again costs, named before it runs (#131).
    function retranscribeWarning() {
        var engine = String(root.notesAudio.engine || "the speech engine");
        return "Transcribe this meeting again with " + engine + "? Your transcript edits are lost, bookmarks move to the nearest new line, and the notes are written again."
            + (root.notesAudio.engine_local === true ? "" : " The audio is sent to " + engine + ".");
    }
    function retranscribe(meeting) {
        root.error = "";
        root.client.send("meetings.retranscribe", { meeting: meeting }, function(r) {
            if (root.selectedId !== meeting) return;
            if (r.ok) { root.retranscribeStatus = "Transcribing again…"; root.fetchNotes(meeting); }
            else root.error = String(r.error || "request failed");
        });
    }
    function deleteAudio(meeting) {
        root.error = "";
        root.client.send("audio.delete", { meeting: meeting }, function(r) {
            if (root.selectedId !== meeting) return;
            if (r.ok) { root.retranscribeStatus = ""; root.fetchNotes(meeting); } else root.error = String(r.error || "request failed");
        });
    }
    function regenerate(replaceEdits, meeting) {
        root.error = "";
        root.client.send("notes.regenerate", replaceEdits ? { meeting: meeting, replace_edits: true } : { meeting: meeting }, function(r) {
            if (!r.ok && root.selectedId === meeting) root.error = String(r.error || "request failed");
        });
    }
    function select(s) {
        if (String(s.id) !== root.selectedId) root.retranscribeStatus = "";
        if (root.editingMeeting !== "" && String(s.id) !== root.editingMeeting) {
            if (root.notesDirty()) {
                root.confirmRequested("Discard your changes to the notes?", "Discard", function() { root.stopEdit(); root.select(s); }, null);
                return;
            }
            root.stopEdit();
        }
        var id = String(s.id);
        root.selectedId = id;
        root.narrowNotes = s.kind === "meeting" && !root.wideNotes;
        root.menuFor = "";
        root.error = "";
        root.notes = "";
        root.notesStale = false;
        root.notesDiscardable = false;
        root.notesCaptureInterrupted = !!(s && s.capture_interrupted);
        root.recapStatus = ""; root.recapError = "";
        root.notesRequest++;
        root.notesProcessing = false;
        root.askSeries = false;
        root.seriesInfo = null; root.seriesOffer = null; root.seriesHidden = false; root.seriesBackfill = true; root.seriesError = ""; root.seriesRequest++;
        root.notesChunks = []; root.meetingItems = []; root.minorOpen = false; root.meetingBookmarks = []; root.meetingSpeakerStats = []; root.statsLoadedFor = ""; root.lastStatsAt = 0; root.meetingShots = []; root.shotOpen = ""; root.shotData = "";
        if (s.kind !== "meeting") { root.notesPhase = ""; return; }
        if (!root.wideNotes) notesBack.forceActiveFocus();
        root.notesMeeting = s.id;   // an export.done for the meeting being read shows its status line
        root.notesPhase = "loading";
        root.fetchNotes(s.id);
        root.fetchMeetingView(s.id);
        root.fetchSpeakerStats(s.id);
        root.fetchSeries(s.id);
    }
    // As with the notes, a reply lands only while that meeting is still selected and the request is the latest.
    function fetchSeries(meeting) {
        var id = String(meeting);
        var request = ++root.seriesRequest;
        root.client.send("series.suggest", { meeting: meeting }, function(r) {
            if (root.selectedId !== id || root.seriesRequest !== request) return;
            root.seriesInfo = r.ok && r.data ? r.data.series || null : null;
            root.seriesOffer = r.ok && r.data ? r.data.suggestion || null : null;
        });
    }
    function seriesDone(id, r) {
        if (r.ok) root.client.refreshSeries();   // the composer's list, whatever is selected now
        if (root.selectedId !== id) return;
        root.seriesError = r.ok ? "" : root.client.plainError(r.error || "Could not change the series.");
        root.fetchSeries(id);
    }
    function acceptSeries() {
        var id = root.selectedId, offer = root.seriesOffer;
        if (!offer) return;
        var args = { meeting: id, backfill: root.seriesBackfill && offer.earlier > 0 };
        if (offer.existing) args.series = offer.existing.id;
        root.client.send("series.accept", args, function(r) { root.seriesDone(id, r); });
    }
    function leaveSeries() {
        var id = root.selectedId;
        root.client.send("meetings.set_series", { meeting: id, series: null }, function(r) { root.seriesDone(id, r); });
    }
    function back() {
        if (!root.narrowNotes || root.wideNotes) return false;
        root.narrowNotes = false;
        var index = restoreList.currentIndex;
        if (index >= 0 && index < restoreList.count) {
            restoreList.positionViewAtIndex(index, ListView.Contain);
            if (restoreList.currentItem && restoreList.currentItem.rowId === root.selectedId) restoreList.currentItem.forceActiveFocus();
            else restoreList.forceActiveFocus();
        } else restoreList.forceActiveFocus();
        return true;
    }
    // Typed-note writes; the notes.typed.changed event refreshes the list.
    function typedSend(cmd, args, done) {
        root.typedError = "";
        root.client.send(cmd, args, function(r) {
            if (!r.ok) root.typedError = String(r.error || "request failed");
            else if (done) done();
        });
    }
    // The reply lands only while that meeting is still selected; a live refresh keeps the old text until it does.
    function fetchNotes(meeting) {
        var id = String(meeting);
        var request = ++root.notesRequest;
        root.client.send("notes.get", { meeting: meeting }, function(r) {
            if (root.selectedId !== id || root.notesRequest !== request) return;
            root.notes = r.ok ? String((r.data && r.data.text !== undefined) ? r.data.text : r.data) : String(r.error || "request failed");
            root.notesStale = r.ok && !!r.data && r.data.stale === true;
            root.notesDiscardable = r.ok && !!r.data && r.data.discardable === true;
            root.notesCaptureInterrupted = r.ok && !!r.data && r.data.capture_interrupted === true;
            root.recapStatus = r.ok && r.data ? String(r.data.status || "") : "";
            root.recapError = r.ok && r.data ? String(r.data.error || "") : "";
            root.notesProcessing = r.ok && !!r.data && r.data.processing === true;
            root.notesChunks = r.ok && r.data && Array.isArray(r.data.chunks) ? r.data.chunks : [];
            root.notesTyped = r.ok && r.data && Array.isArray(r.data.typed) ? r.data.typed : [];
            root.notesEdited = r.ok && !!r.data && r.data.edited === true;
            root.notesCanRevert = r.ok && !!r.data && r.data.can_restore_generated === true;
            root.notesCanUndo = r.ok && !!r.data && r.data.can_undo === true;
            root.notesAudio = r.ok && r.data && r.data.audio ? r.data.audio : ({ kept: false });
            root.notesSplit = r.ok && !!r.data && r.data.split === true;
            root.notesPhase = !r.ok ? "error" : (root.notes === "" ? "empty" : "ready");
        });
    }
    // The daemon decides: a tracked export needs the ordinary confirmation, anything else refused keeps the meeting.
    function discardSession() {
        var id = root.selectedId;
        var s = root.selectedSession || { id: id, kind: "meeting", title: "this meeting" };
        root.client.send("session.discard", { id: s.id }, function(r) {
            var e = String(r.error || "");
            if (r.ok) {
                if (root.selectedId === String(s.id)) { root.selectedId = ""; root.narrowNotes = false; root.notesPhase = ""; root.notes = ""; }
                root.load();
            } else if (root.selectedId !== String(s.id)) return;   // another meeting is shown now
            else if (e.indexOf("needs_confirmation:") === 0) root.deleteSession(s, true);
            else {
                root.exportStatus = e.indexOf("not_discardable:") === 0 ? "This meeting is kept." : root.client.plainError(e || "Discard failed.");
                root.fetchNotes(s.id);
            }
        });
    }
    function deleteSession(s, discard) {
        var id = s.id, rid = String(s.id);
        var deleted = function(outcome) {
            if (outcome !== "") root.exportStatus = outcome;
            if (root.selectedId === rid) {
                root.selectedId = "";
                root.narrowNotes = false;
                root.notes = "";
                root.notesStale = false;
                root.recapStatus = "";
                root.recapError = "";
                root.notesProcessing = false;
                root.notesCaptureInterrupted = false;
                root.notesPhase = "";
            }
            root.menuFor = "";
            root.load();
        };
        if (s.kind !== "meeting") {
            root.confirmRequested("Delete \"" + s.title + "\"? This chat is removed.", "Delete", function(done) {
                root.client.send("session.delete", { id: id }, function(r) {
                    if (!r.ok) { done(false, root.client.plainError(r.error || "Delete failed."), false); return; }
                    done(true);
                    deleted("");
                });
            }, { async: true });
            return;
        }
        root.client.deleteWithPreview({
            previewCmd: "session.delete.preview",
            deleteCmd: discard ? "session.discard" : "session.delete",
            discard: !!discard,
            id: id,
            baseMessage: "Delete \"" + s.title + "\"? The transcript, notes and items of this meeting are removed.",
            confirmRequested: root.confirmRequested,
            onPreviewError: function(err) { root.exportStatus = err; },
            onError: function(err) { root.exportStatus = err; },
            onSuccess: deleted
        });
    }
    function fetchSpeakerStats(meeting) {
        var id = String(meeting);
        if (id === "") return;
        var now = Date.now();
        if (root.statsLoadedFor === id && now - root.lastStatsAt < 10000) return;
        root.statsLoadedFor = id;
        root.lastStatsAt = now;
        root.client.send("meetings.speaker_stats", { meeting: meeting }, function(r) {
            if (r.ok && root.selectedId === id) root.meetingSpeakerStats = r.data || [];
        });
    }
    function fetchMeetingView(meeting) {
        var id = String(meeting);
        root.client.send("items.list", { meeting: meeting }, function(r) { if (r.ok && root.selectedId === id) root.meetingItems = r.data || []; });
        root.client.send("bookmarks.list", { meeting: meeting }, function(r) { if (r.ok && root.selectedId === id) root.meetingBookmarks = r.data || []; });
        root.fetchShots(meeting);
    }
    function fetchShots(meeting) {
        var id = String(meeting);
        root.client.send("screenshots.list", { meeting: meeting }, function(r) { if (r.ok && root.selectedId === id) root.meetingShots = r.data || []; });
    }
    function toggleShot(shot) {   // preview on click; the image is fetched only now
        var id = String(shot.id);
        if (root.shotOpen === id) { root.shotOpen = ""; root.shotData = ""; return; }
        root.shotOpen = id; root.shotData = "";
        root.client.send("screenshots.get", { id: shot.id }, function(r) {
            if (r.ok && r.data && root.shotOpen === id) root.shotData = "data:" + r.data.mime + ";base64," + r.data.data;
        });
    }
    function openMeeting(meeting) {   // "Open transcript": restore it, no jump
        if (String(meeting) === root.client.currentMeeting) { root.closeRequested(); return; }
        if (root.client.recording) return;
        root.client.send("session.restore", { id: meeting }, function(r) {
            if (r.ok) root.closeRequested();
            else root.error = String(r.error || "request failed");
        });
    }
    // Run a recipe on a meeting from its page: restore it as Open transcript does, then run it
    // with that meeting's id, so the daemon refuses if another client switched the session (#129).
    function runRecipeOn(meeting, recipe) {
        var go = function() { root.client.askCommand("recipes.run", { id: recipe.id, meeting: String(meeting) }, String(recipe.name)); root.recipesOpen = false; root.closeRequested(); };
        if (String(meeting) === root.client.currentMeeting) { go(); return; }
        if (root.client.recording) return;
        root.client.send("session.restore", { id: meeting }, function(r) {
            if (r.ok) go();
            else root.error = String(r.error || "request failed");
        });
    }
    function editRecipe(r) { root.recipeSel = r ? r.id : -1; recipeName.text = r ? String(r.name) : ""; recipePrompt.text = r ? String(r.prompt) : ""; root.recipeError = ""; }
    function recipeSend(cmd, args, done) {
        root.client.send(cmd, args, function(r) { if (!r.ok) { root.recipeError = String(r.error || "request failed"); return; } root.recipeError = ""; if (done) done(r.data); });
    }
    onRecipesChanged: if (root.recipeSel >= 0 && !root.recipes.some(function(r) { return r.id === root.recipeSel; })) root.editRecipe(null)
    onSelectedIdChanged: root.recipesOpen = false
    function capHeadings(md) {
        var lines = String(md).split("\n"), out = [], fence = "";   // the open fence's marker: only the same marker closes it
        for (var i = 0; i < lines.length; i++) {
            var line = lines[i], heading = fence ? null : line.match(/^ {0,3}#{1,6}[ \t]+(.*?)(?:[ \t]+#+)?[ \t]*$/);
            var mark = line.match(/^ {0,3}(```|~~~)/);
            if (mark && (!fence || mark[1] === fence)) { fence = fence ? "" : mark[1]; out.push(line); }
            else if (heading && heading[1].replace(/\*\*/g, "").trim() !== "") out.push("", "**" + heading[1].replace(/\*\*/g, "") + "**", "");
            else out.push(line);
        }
        return out.join("\n");
    }
    function searchLines() {
        var q = root.query.trim();
        if (q.length < 2) { root.lineHits = []; root.linesDoneFor = ""; return; }
        root.linesDoneFor = "";
        root.client.send("transcript.search", { query: q }, function(r) {
            if (root.query.trim() !== q) return;
            root.lineHits = r.ok ? (r.data || []) : [];
            if (r.ok) root.linesDoneFor = q;   // a failed search is not "No results"
        });
    }
    function openHit(h) {
        if (String(h.meeting) === root.client.currentMeeting) { root.closeRequested(); root.client.openLine(String(h.id)); return; }
        if (root.client.recording) return;
        root.client.pendingJump = { meeting: String(h.meeting), id: String(h.id) };
        root.client.send("session.restore", { id: h.meeting }, function(r) {
            if (r.ok) root.closeRequested();
            else { root.client.pendingJump = null; root.error = String(r.error || "request failed"); }
        });
    }

    function match(s) { return root.query === "" || String(s).toLowerCase().indexOf(root.query.toLowerCase()) >= 0; }
    function ask() {
        var q = root.query.trim();
        if (q.length < 3 || root.asking) return;
        var seq = ++root.askSeq;
        var args = { question: q };
        if (root.askSeries && root.seriesInfo) args.series = String(root.seriesInfo.id);
        root.asking = true;
        root.askCard = { question: q, answer: "", sources: [], searched: 0, provider: "", cloud: false, error: "" };
        root.client.send("meetings.ask", args, function(r) {
            if (seq !== root.askSeq) return;
            root.asking = false;
            root.askCard = r.ok ? Object.assign({ question: q, error: "" }, r.data || {})
                : { question: q, answer: "", sources: [], searched: 0, error: root.client.plainError(r.error || "request failed") };
        });
    }
    function closeAsk() { root.askSeq++; root.asking = false; root.askCard = null; }
    function askDate(s) { var t = root.when({ started_at: s.started_at }); return t ? Qt.formatDate(new Date(t), Qt.locale().dateFormat(Locale.ShortFormat)) : ""; }
    function askChipText(s) { return String(s.title || "Meeting") + " · " + root.askDate(s) + (s.kind === "line" ? " " + root.client.fmtTime(Number(s.t0) || 0) : ""); }
    function openAskSource(s) {
        if (s.kind === "line") root.openHit({ meeting: String(s.meeting), id: String(s.id) });
        else root.selectById(String(s.meeting));
    }

    function endpointHost(url) {
        var m = String(url || "").match(/^https?:\/\/([^\/]+)/);
        return m ? m[1] : String(url || "");
    }
    function openPresetList() {
        root.error = "";
        root.provMode = "presets";
        root.client.send("presets.list", {}, function(r) { if (r.ok) root.presets = r.data || []; });
    }
    function openPresetForm(p) {
        root.error = "";
        root.editId = "";
        root.formPreset = String(p.preset || "");
        provName.text = String(p.name || "");
        provEndpoint.text = String(p.endpoint || "");
        provModel.text = String(p.model || "");
        provKey.text = "";
        root.testMessage = "";
        root.testingProvider = false;
        root.provMode = "form";
    }
    function openEditProvider(p) {
        root.error = "";
        root.editId = String(p.id || "");
        root.formPreset = "";
        provName.text = String(p.name || "");
        provEndpoint.text = String(p.endpoint || "");
        provModel.text = String(p.model || "");
        provKey.text = "";
        root.testMessage = "";
        root.testingProvider = false;
        root.provMode = "form";
    }
    function testProvider() {
        root.error = "";
        root.testMessage = "";
        root.testingProvider = true;
        var epoch = root.formEpoch;
        var args = { name: provName.text.trim(), model: provModel.text.trim(), endpoint: provEndpoint.text.trim() };
        if (root.editId !== "") args.id = root.editId;
        else args.preset = root.formPreset;
        if (root.formNeedsKey && provKey.text !== "") args.api_key = provKey.text;
        root.client.send("providers.test", args, function(r) {
            if (epoch !== root.formEpoch) return;
            root.testingProvider = false;
            if (!r.ok) root.testMessage = "Error: " + String(r.error || "request failed");
            else if (r.data && r.data.message !== undefined) root.testMessage = String(r.data.message);
            else root.testMessage = r.data && r.data.ok ? "Connected." : "Connection failed.";
        });
    }
    function saveProvider() {
        root.error = "";
        var args = {
            name: provName.text.trim(),
            model: provModel.text.trim(),
            endpoint: provEndpoint.text.trim()
        };
        if (root.editId !== "") {
            args.id = root.editId;
            if (root.formNeedsKey && provKey.text !== "") args.api_key = provKey.text;
            root.client.send("providers.update", args, function(r) {
                if (!r.ok) { root.error = String(r.error || "request failed"); return; }
                provKey.text = "";
                root.provMode = "";
                root.load();
            });
        } else {
            args.preset = root.formPreset;
            if (root.formNeedsKey && provKey.text !== "") args.api_key = provKey.text;
            root.client.send("providers.add", args, function(r) {
                if (!r.ok) { root.error = String(r.error || "request failed"); return; }
                provKey.text = "";
                root.provMode = "";
                root.load();
            });
        }
    }

    function refreshSessions() { root.client.send("session.list", {}, function(r) { if (r.ok) root.sessions = r.data || []; }); }
    function load() {
        root.refreshSessions();
        root.reload();
        root.client.send("providers.list", {}, function(r) { if (r.ok) root.providers = r.data || []; });
        if (root.tab === "providers") {
            root.client.send("providers.status", {}, function(r) { if (r.ok) { var m = {}; (r.data || []).forEach(function(row) { m[row.id] = row; }); root.status = m; } });
            root.client.send("presets.list", {}, function(r) { if (r.ok) root.presets = r.data || []; });
        }
        if (root.tab === "settings") root.client.refreshVoice();
        root.search();
        root.loadPrompt();
        root.client.refreshCandidates();
    }
    function search() {
        root.client.send("settings.search", { query: root.query }, function(r) { if (r.ok) root.found = (r.data || []).filter(function(f) { return String(f.key).indexOf("overlay_") !== 0 && String(f.key).indexOf("compact_") !== 0 && f.key !== "voice_check_paused"; }); });
    }

    function loadPrompt() {
        root.client.send("prompts.get", { mode: root.promptMode, kind: root.promptKind }, function(r) {
            promptText.text = r.ok ? String((r.data && r.data.text !== undefined) ? r.data.text : r.data) : "";
        });
    }

    property string error: ""   // the last failed request made from here, shown under the search field
    property var recipes: []        // recipes.list (#129), loaded by the overlay
    property bool recipesOpen: false   // the meeting page's Recipes row
    property bool recipesView: false   // the Prompts tab shows Recipes instead of a mode's prompt
    property int recipeSel: -1         // the recipe in the editor; -1 = a new one
    property string recipeError: ""
    onProvModeChanged: { root.formEpoch++; if (root.provMode !== "form") { provKey.text = ""; root.testMessage = ""; root.testingProvider = false; } }
    onTabChanged: { root.error = ""; root.provMode = ""; root.narrowNotes = false; root.load(); }
    onVisibleChanged: { if (!visible) { root.provMode = ""; root.narrowNotes = false; root.closeAsk(); } }   // closing drops a typed key and an ask
    onPromptModeChanged: root.loadPrompt()
    onPromptKindChanged: root.loadPrompt()
    Component.onCompleted: root.load()

    Timer { id: linesTimer; interval: 300; onTriggered: root.searchLines() }
    Timer {
        id: speakerStatsTimer
        interval: 10200
        repeat: true
        running: root.visible && root.tab === "restore" && root.client.recording && root.selectedId !== "" && root.selectedId === root.client.currentMeeting
        onTriggered: root.fetchSpeakerStats(root.selectedId)
    }

    Connections {
        target: root.client
        function onLibraryError(message) { root.error = message; }
        function onNotesTyped(meeting) { if (String(meeting) === root.selectedId) root.fetchNotes(meeting); }
        function onRetranscribeProgress(meeting, done, total) { if (String(meeting) === root.selectedId) root.retranscribeStatus = "Transcribing again: " + done + " of " + total + " minutes"; }
        function onRetranscribeDone(meeting, error, notice) {
            if (String(meeting) !== root.selectedId) return;
            root.retranscribeStatus = error !== "" ? "Not transcribed again: " + root.client.plainError(error) : (notice !== "" ? notice : "Transcribed again");
            root.fetchNotes(meeting);
        }
        function onItemsChangedFor(meeting) { if (String(meeting) === root.selectedId) root.fetchMeetingView(meeting); }   // an agent's edit (#133)
        function onSpeakerRenamedFor(meeting) { if (String(meeting) === root.selectedId) { root.fetchNotes(meeting); root.fetchMeetingView(meeting); } }
        function onNotesUpdated(meeting) {
            root.load();
            if (String(meeting) === root.selectedId) { root.fetchNotes(meeting); root.fetchMeetingView(meeting); }   // in place: no "Loading", the menu stays
        }
        function onNotesProcessing(meeting, processing) {
            if (String(meeting) !== root.selectedId) return;
            root.notesProcessing = processing;
            root.fetchNotes(meeting);
            if (!processing) root.fetchMeetingView(meeting);
        }
        function onMeetingError(meeting, message) {
            if (String(meeting) === root.selectedId) root.error = message;
        }
        function onExportDone(meeting, path) { if (root.notesMeeting !== null && String(root.notesMeeting) === String(meeting) && path !== "") root.exportStatus = "Exported to " + path; }
        function onProvidersChanged() { root.load(); }
    }

    Column {
        anchors.fill: parent
        spacing: Style.spacing.md

        Flow {   // wraps rather than running past the card edge on a narrow card
            width: parent.width
            spacing: Style.spacing.xs
            Repeater {
                model: root.tabs
                IconButton { ts: root.theme.ts;
                    required property string modelData
                    objectName: "tab-" + modelData
                    text: modelData.charAt(0).toUpperCase() + modelData.slice(1)
                    active: root.tab === modelData
                    onClicked: root.tab = modelData
                }
            }
        }

        PanelSeparator {}

        Row {
            width: parent.width
            spacing: Style.spacing.xs
            Input {
                objectName: "search"
                ts: root.theme.ts
                width: parent.width - (askRow.visible ? askRow.width + parent.spacing : 0)
                placeholderText: root.tab === "restore" ? "Search meetings, chats and transcripts" : "Search settings, chats, profiles"
                onTextChanged: { root.query = text; root.search(); root.linesDoneFor = ""; linesTimer.restart(); }
            }
            Row {   // ask the field's text across meetings (#132); Enter still searches
                id: askRow
                visible: root.tab === "restore"
                spacing: Style.spacing.xs
                IconButton {
                    objectName: "askScope"
                    visible: !!root.seriesInfo
                    ts: root.theme.ts
                    bordered: true
                    text: root.askSeries && root.seriesInfo ? String(root.seriesInfo.name) : "All meetings"
                    tooltipText: "Ask across all meetings, or only this meeting's series"
                    onClicked: root.askSeries = !root.askSeries
                }
                IconButton {
                    objectName: "askButton"
                    ts: root.theme.ts
                    bordered: true
                    enabled: root.query.trim().length >= 3 && !root.asking
                    opacity: enabled ? 1 : 0.5
                    text: "Ask"
                    tooltipText: "Ask this across your meetings; the answer cites them"
                    onClicked: root.ask()
                }
            }
        }
        UiText {
            objectName: "noResults"
            visible: root.tab === "restore" && (root.wideNotes || !root.narrowNotes) && root.query.trim().length >= 2 && restoreList.count === 0 && root.linesDoneFor === root.query.trim() && root.lineHits.length === 0
            width: parent.width
            textFormat: Text.PlainText
            text: "No results"
            color: Commons.Color.popups.text
            opacity: root.theme.dim
            font.pixelSize: root.theme.caption
        }
        UiText {   // a failed request from the shown tab
            visible: root.error !== ""
            width: parent.width
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            text: "Error: " + root.error
            color: Commons.Color.popups.text
            font.pixelSize: root.theme.caption
        }

        // Restore: chats and meetings with their notes.
        UiText {   // outside the columns: Export now is on a row, so this must show whichever is on screen
            id: exportStatusText
            objectName: "exportStatus"
            visible: root.tab === "restore" && root.exportStatus !== ""
            width: parent.width
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            text: root.exportStatus
            color: Commons.Color.popups.text
            font.pixelSize: root.theme.caption
        }
        Rectangle {   // the answer to an ask across meetings (#132)
            id: askBox
            objectName: "askCard"
            visible: root.tab === "restore" && root.askCard !== null
            width: parent.width
            height: visible ? Math.min(askCol.implicitHeight + Style.spacing.sm * 2, Style.space(320) * root.theme.ts) : 0
            radius: root.theme.radius
            color: Qt.alpha(Commons.Color.foreground, 0.06)
            border.color: Qt.alpha(Commons.Color.popups.border, 0.6)
            Flickable {
                anchors.fill: parent; anchors.margins: Style.spacing.sm
                contentHeight: askCol.implicitHeight
                clip: true
                Column {
                    id: askCol
                    width: parent.width
                    spacing: Style.spacing.xs
                    RowLayout {
                        width: parent.width
                        UiText {
                            objectName: "askQuestion"
                            Layout.fillWidth: true
                            textFormat: Text.PlainText; wrapMode: Text.Wrap
                            text: root.askCard ? String(root.askCard.question) : ""
                            color: Commons.Color.popups.text; font.pixelSize: root.theme.body; font.bold: true
                        }
                        IconButton { objectName: "askClose"; ts: root.theme.ts; iconText: String.fromCodePoint(0xf0156); tooltipText: "Close the answer"; onClicked: root.closeAsk() }
                    }
                    UiText {
                        objectName: "askStatus"
                        visible: root.asking || (root.askCard !== null && root.askCard.error !== "")
                        width: parent.width
                        textFormat: Text.PlainText; wrapMode: Text.Wrap
                        text: root.asking ? "Asking across meetings…" : root.askCard ? "Error: " + root.askCard.error : ""
                        color: Commons.Color.popups.text; opacity: root.theme.dim; font.pixelSize: root.theme.caption
                    }
                    UiText {
                        objectName: "askAnswer"
                        visible: !root.asking && root.askCard !== null && String(root.askCard.answer || "") !== ""
                        width: parent.width
                        textFormat: Text.MarkdownText; wrapMode: Text.Wrap
                        text: root.askCard ? String(root.askCard.answer || "") : ""
                        color: Commons.Color.popups.text; font.pixelSize: root.theme.body
                        onLinkActivated: function(link) { Qt.openUrlExternally(link); }
                    }
                    Flow {
                        objectName: "askSources"
                        visible: !root.asking && root.askCard !== null && (root.askCard.sources || []).length > 0
                        width: parent.width
                        spacing: Style.spacing.xs
                        UiText { height: root.theme.ctl; verticalAlignment: Text.AlignVCenter; textFormat: Text.PlainText; text: "Based on"; color: Commons.Color.popups.text; opacity: root.theme.dim; font.pixelSize: root.theme.caption }
                        Repeater {
                            model: root.askCard ? root.askCard.sources || [] : []
                            IconButton {
                                required property var modelData
                                required property int index
                                objectName: "askChip" + index
                                ts: root.theme.ts
                                bordered: true
                                text: root.askChipText(modelData)
                                tooltipText: modelData.kind === "line" && root.client.recording && String(modelData.meeting) !== root.client.currentMeeting
                                    ? "Opens after the recording" : String(modelData.snippet || "Open this meeting's notes")
                                onClicked: root.openAskSource(modelData)
                            }
                        }
                    }
                    RowLayout {
                        visible: !root.asking && root.askCard !== null && root.askCard.error === ""
                        width: parent.width
                        UiText {
                            objectName: "askFrom"
                            Layout.fillWidth: true
                            textFormat: Text.PlainText; wrapMode: Text.Wrap
                            text: root.askCard ? "From " + Number(root.askCard.searched || 0) + (Number(root.askCard.searched) === 1 ? " meeting" : " meetings")
                                + (root.askCard.provider ? " · answered by " + root.askCard.provider + (root.askCard.cloud ? " · cloud" : "") : "") : ""
                            color: Commons.Color.popups.text; opacity: root.theme.dim; font.pixelSize: root.theme.caption
                        }
                        IconButton {
                            id: askCopy
                            objectName: "askCopy"
                            property bool copied: false
                            visible: root.askCard !== null && String(root.askCard.answer || "") !== ""
                            ts: root.theme.ts
                            text: copied ? "Copied" : "Copy"
                            onClicked: { root.client.copy(String(root.askCard.answer)); copied = true; askCopied.restart(); }
                            Timer { id: askCopied; interval: 1500; onTriggered: askCopy.copied = false }
                        }
                    }
                }
            }
        }
        Item {
            visible: root.tab === "restore"
            width: parent.width
            height: Math.max(0, parent.height - y)
            Column {
                id: restoreColumn
                property string geoColumn: "restoreColumn"
                visible: root.wideNotes || !root.narrowNotes
                width: root.wideNotes ? parent.width * 0.45 : parent.width
                height: parent.height
                spacing: Style.spacing.md
                ListView {
                    id: restoreList
                    objectName: "restoreList"
                    width: parent.width; height: Math.max(0, parent.height - (linesBox.visible ? linesBox.height + Style.spacing.md : 0))
                    clip: true
                    model: root.sessions.filter(function(s) { return root.match(s.title); }).sort(function(a, b) { return root.when(b) - root.when(a); })
                    delegate: Item {
                        id: rrow
                        required property var modelData
                        required property int index
                        readonly property string rowId: String(modelData.id)
                        readonly property string dateText: { var t = root.when(modelData); return t ? Qt.formatDateTime(new Date(t), Qt.locale().dateTimeFormat(Locale.ShortFormat)) : ""; }
                        readonly property string accName: Accessible.name
                        objectName: modelData.kind === "meeting" ? "openNotes" : "openChat"
                        width: ListView.view.width
                        height: rowColumn.implicitHeight
                        activeFocusOnTab: true
                        Accessible.role: Accessible.Button
                        Accessible.name: (modelData.kind === "meeting" ? "Meeting: " : "Chat: ") + modelData.title + (modelData.kind === "meeting" && modelData.capture_interrupted ? ", interrupted" : "") + ", " + dateText
                        signal clicked()
                        onClicked: { restoreList.currentIndex = index; root.select(modelData); }
                        Keys.onReturnPressed: clicked()
                        Keys.onEnterPressed: clicked()
                        Keys.onSpacePressed: clicked()
                        Accessible.onPressAction: clicked()
                        Rectangle {
                            anchors.fill: parent
                            radius: root.theme.radius
                            color: root.selectedId === rrow.rowId ? Qt.alpha(Commons.Color.accent, 0.18) : "transparent"
                            visible: root.selectedId === rrow.rowId || rrow.activeFocus
                            border.width: rrow.activeFocus ? 2 : 0
                            border.color: Commons.Color.accent
                        }
                        Rectangle {
                            objectName: "selectedBar"
                            visible: root.selectedId === rrow.rowId
                            x: 0; y: 0; width: 3; height: rrow.height
                            color: Commons.Color.accent
                        }
                        TextMetrics { id: kindMetrics; font.family: Style.font.family; font.pixelSize: root.theme.caption; text: "Meeting" }
                        Column {
                            id: rowColumn
                            width: parent.width
                            spacing: Style.spacing.xs
                            RowLayout {
                                id: rowFirst
                                width: parent.width
                                height: root.theme.ctl
                                spacing: root.theme.gap
                                UiText {
                                    Layout.preferredWidth: kindMetrics.width
                                    Layout.alignment: Qt.AlignVCenter
                                    textFormat: Text.PlainText
                                    text: rrow.modelData.kind === "meeting" ? "Meeting" : "Chat"
                                    color: Commons.Color.popups.text
                                    opacity: root.theme.dim
                                    font.pixelSize: root.theme.caption
                                }
                                UiText {
                                    id: rowTitle
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    textFormat: Text.PlainText
                                    elide: Text.ElideRight
                                    mayCut: true
                                    text: rrow.modelData.title
                                    color: Commons.Color.popups.text
                                    font.pixelSize: root.theme.body
                                }
                                IconButton { objectName: "restore"; ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter; text: "Restore"; onClicked: root.client.send("session.restore", { id: rrow.modelData.id }) }
                                IconButton { objectName: "rowMore"; ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter; text: "⋯"; Accessible.name: "More actions"; onClicked: root.menuFor = root.menuFor === rrow.rowId ? "" : rrow.rowId }
                            }
                            Flow {   // date, then duration, lines and interrupted state
                                width: parent.width
                                spacing: root.theme.gap
                                UiText {
                                    objectName: "sessionWhen"
                                    textFormat: Text.PlainText
                                    text: rrow.dateText
                                    color: Commons.Color.popups.text
                                    opacity: root.theme.dim
                                    font.pixelSize: root.theme.caption
                                }
                                UiText {
                                    visible: rrow.modelData.kind === "meeting" && (Number(rrow.modelData.duration_seconds) > 0 || Number(rrow.modelData.line_count) > 0)
                                    textFormat: Text.PlainText
                                    text: (Number(rrow.modelData.duration_seconds) > 0 ? (Number(rrow.modelData.duration_seconds) < 60 ? "< 1 min" : Math.floor(Number(rrow.modelData.duration_seconds) / 60) + " min") : "") + (Number(rrow.modelData.duration_seconds) > 0 && Number(rrow.modelData.line_count) > 0 ? " · " : "") + (Number(rrow.modelData.line_count) > 0 ? Number(rrow.modelData.line_count) + " lines" : "")
                                    color: Commons.Color.popups.text
                                    opacity: root.theme.dim
                                    font.pixelSize: root.theme.caption
                                }
                                UiText {
                                    objectName: "sessionInterrupted"
                                    visible: rrow.modelData.kind === "meeting" && !!rrow.modelData.capture_interrupted
                                    textFormat: Text.PlainText
                                    text: "Interrupted"
                                    color: Commons.Color.popups.text
                                    opacity: root.theme.dim
                                    font.italic: true
                                    font.pixelSize: root.theme.caption
                                }
                            }
                            Row {
                                visible: root.menuFor === rrow.rowId
                                width: parent.width
                                height: visible ? root.theme.ctl : 0
                                spacing: root.theme.gap
                                layoutDirection: Qt.RightToLeft
                                IconButton { objectName: "deleteSession"; ts: root.theme.ts; text: "Delete"; onClicked: root.deleteSession(rrow.modelData) }
                                IconButton { objectName: "exportNow"; ts: root.theme.ts; text: "Export now"; visible: rrow.modelData.kind === "meeting"; onClicked: root.exportMeeting(rrow.modelData.id) }
                            }
                        }
                        MouseArea {
                            x: 0; y: 0; width: rowTitle.x + rowTitle.width; height: rowFirst.height
                            cursorShape: Qt.PointingHandCursor
                            onClicked: rrow.clicked()
                        }
                    }
                }
                Item {   // transcript lines that match the search
                    id: linesBox
                    objectName: "linesBox"
                    visible: root.lineHits.length > 0
                    width: parent.width
                    height: visible ? Math.min(linesHead.height + linesList.contentHeight + Style.spacing.xs, Math.max(root.theme.ctl * 3, parent.height * 0.4)) : 0
                    UiText { id: linesHead; textFormat: Text.PlainText; text: "Lines"; color: Commons.Color.popups.text; opacity: root.theme.dim; font.pixelSize: root.theme.caption; font.bold: true }
                    ListView {
                        id: linesList
                        objectName: "lineHits"
                        anchors { top: linesHead.bottom; topMargin: Style.spacing.xs; left: parent.left; right: parent.right; bottom: parent.bottom }
                        clip: true
                        spacing: Style.spacing.xs
                        model: root.lineHits
                        delegate: Item {
                            id: hit
                            objectName: "lineHit" + index
                            required property var modelData
                            required property int index
                            readonly property bool canOpen: String(modelData.meeting) === root.client.currentMeeting || !root.client.recording
                            width: ListView.view.width
                            height: hcol.implicitHeight
                            opacity: canOpen ? 1 : 0.6
                            Accessible.role: Accessible.Button
                            Accessible.name: String(modelData.text)
                            Accessible.onPressAction: { if (hit.canOpen) root.openHit(hit.modelData); }
                            Column {
                                id: hcol
                                width: parent.width
                                UiText {
                                    width: parent.width
                                    textFormat: Text.StyledText
                                    wrapMode: Text.Wrap
                                    maximumLineCount: 2
                                    elide: Text.ElideRight
                                    mayCut: true
                                    text: root.esc(root.client.fmtTime(hit.modelData.t0)) + " \u00b7 " + root.esc(hit.modelData.speaker || (hit.modelData.who === "mic" ? "You" : hit.modelData.who === "room" ? "Room" : "Them")) + ": " + root.marked(hit.modelData.text, root.query.trim())
                                    color: Commons.Color.popups.text
                                    font.pixelSize: root.theme.body
                                }
                                UiText {
                                    width: parent.width
                                    textFormat: Text.PlainText
                                    elide: Text.ElideRight
                                    mayCut: true
                                    text: String(hit.modelData.title || "") + (hit.canOpen ? "" : "  \u00b7  Stop recording to open")
                                    color: Commons.Color.popups.text
                                    opacity: root.theme.dim
                                    font.pixelSize: root.theme.caption
                                }
                            }
                            MouseArea { anchors.fill: parent; enabled: hit.canOpen; cursorShape: Qt.PointingHandCursor; onClicked: root.openHit(hit.modelData) }
                        }
                    }
                }
            }
            Column {
                id: notesColumn
                property string geoColumn: "notesColumn"
                visible: root.wideNotes || root.narrowNotes
                x: root.wideNotes ? restoreColumn.width + Style.spacing.md : 0
                width: parent.width - x
                height: parent.height
                spacing: Style.spacing.md
                Accessible.role: Accessible.Pane
                Accessible.name: "Meeting notes"
                IconButton {
                    id: notesBack
                    objectName: "notesBack"
                    visible: !root.wideNotes && root.narrowNotes
                    ts: root.theme.ts
                    text: "Back to sessions"
                    onClicked: root.back()
                }
                UiText {
                    objectName: "notesEmpty"
                    visible: root.notesPhase === ""
                    width: parent.width
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    text: root.selectedId === "" ? "Select a meeting to read its notes" : "Chats have no notes. Use Restore to open this one."
                    color: Commons.Color.popups.text
                    font.pixelSize: root.theme.body
                    Accessible.role: Accessible.StaticText
                    Accessible.name: text
                }
                ScrollView {   // long notes scroll
                    id: notesBox
                    objectName: "notesBox"
                    visible: root.notesPhase !== ""
                    width: parent.width
                    height: visible ? Math.max(0, parent.height - y) : 0
                    contentWidth: availableWidth
                    clip: true
                    TextMetrics { id: notesMetrics; font.family: Style.font.family; font.pixelSize: root.theme.body; text: "n" }
                    Column {
                        id: notesText
                        readonly property real textW: Math.min(Math.max(0, notesBox.availableWidth - 2 * Style.spacing.md), 80 * notesMetrics.advanceWidth)   // 80 characters a line
                        x: Style.spacing.md
                        width: textW
                        spacing: Style.spacing.xs
                        topPadding: Style.spacing.md
                        bottomPadding: Style.spacing.md
                        Column {
                            objectName: "notesTitle"
                            width: parent.width
                            UiText {
                                width: parent.width
                                textFormat: Text.PlainText
                                text: root.selectedSession ? String(root.selectedSession.title) : (root.selectedId !== "" ? "this meeting" : "")
                                wrapMode: Text.Wrap   // a long title grows the header instead of being cut
                                color: Commons.Color.popups.text
                                font.pixelSize: root.theme.subtitle
                                font.bold: true
                            }
                            UiText {
                                width: parent.width
                                textFormat: Text.PlainText
                                text: { var t = root.selectedSession ? root.when(root.selectedSession) : 0; return t ? Qt.formatDateTime(new Date(t), Qt.locale().dateTimeFormat(Locale.ShortFormat)) : ""; }
                                color: Commons.Color.popups.text
                                opacity: root.theme.dim
                                font.pixelSize: root.theme.caption
                            }
                            IconButton {
                                id: copyNotes
                                objectName: "copyNotes"
                                property bool copied: false
                                visible: root.notesPhase === "ready"
                                ts: root.theme.ts
                                text: copied ? "Copied" : "Copy notes"
                                tooltipText: "Copy the notes as Markdown"
                                onClicked: { root.client.copy(root.notes); copied = true; copiedNotes.restart(); }
                                Timer { id: copiedNotes; interval: 1500; onTriggered: copyNotes.copied = false }
                            }
                        }
                        RowLayout {
                            objectName: "notDiscardRow"
                            visible: root.notesDiscardable
                            width: parent.width
                            spacing: Style.spacing.sm
                            UiText {
                                textFormat: Text.PlainText
                                text: "Not a meeting?"
                                color: Commons.Color.popups.text
                                font.pixelSize: root.theme.caption
                            }
                            IconButton { objectName: "notesDiscard"; ts: root.theme.ts; text: "Discard"; onClicked: root.discardSession() }
                        }
                        ColumnLayout {
                            objectName: "seriesSuggest"
                            visible: !!root.seriesOffer && !root.seriesHidden && !root.seriesInfo
                            width: parent.width
                            spacing: Style.spacing.xs
                            UiText {
                                Layout.fillWidth: true
                                textFormat: Text.PlainText
                                wrapMode: Text.Wrap
                                text: "Recurring meeting."
                                color: Commons.Color.popups.text
                                font.pixelSize: root.theme.caption
                            }
                            RowLayout {
                                Layout.fillWidth: true
                                spacing: Style.spacing.sm
                                IconButton {
                                    objectName: "seriesMake"
                                    ts: root.theme.ts
                                    text: root.seriesOffer ? (root.seriesOffer.existing ? "Join \u201c" + root.seriesOffer.existing.name + "\u201d" : "Make series \u201c" + root.seriesOffer.name + "\u201d") : ""
                                    onClicked: root.acceptSeries()
                                }
                                IconButton { objectName: "seriesNotNow"; ts: root.theme.ts; text: "Not now"; onClicked: root.seriesHidden = true }
                            }
                            RowLayout {
                                visible: !!root.seriesOffer && root.seriesOffer.earlier > 0
                                spacing: Style.spacing.sm
                                Check {
                                    objectName: "seriesBackfill"
                                    ts: root.theme.ts
                                    accessibleName: "Also add earlier meetings"
                                    checked: root.seriesBackfill
                                    onToggled: root.seriesBackfill = !root.seriesBackfill
                                }
                                UiText {
                                    objectName: "seriesEarlier"
                                    textFormat: Text.PlainText
                                    text: root.seriesOffer ? "Also add " + root.seriesOffer.earlier + " earlier " + (root.seriesOffer.earlier === 1 ? "meeting" : "meetings") : ""
                                    color: Commons.Color.popups.text
                                    font.pixelSize: root.theme.caption
                                }
                            }
                        }
                        RowLayout {
                            objectName: "seriesRow"
                            visible: !!root.seriesInfo
                            width: parent.width
                            spacing: Style.spacing.sm
                            UiText {
                                Layout.fillWidth: true
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                text: root.seriesInfo ? "Series: " + root.seriesInfo.name : ""
                                color: Commons.Color.popups.text
                                font.pixelSize: root.theme.caption
                            }
                            IconButton { objectName: "seriesLeave"; ts: root.theme.ts; text: "Leave"; onClicked: root.leaveSeries() }
                        }
                        UiText {
                            objectName: "seriesError"
                            visible: root.seriesError !== ""
                            width: parent.width
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            text: root.seriesError
                            color: Commons.Color.popups.text
                            font.pixelSize: root.theme.caption
                        }
                        Column {   // the user's typed notes (#128): they steer Generate / Regenerate
                            objectName: "typedNotes"
                            visible: root.notesPhase === "ready" || root.notesPhase === "empty"
                            width: parent.width
                            spacing: Style.spacing.xs
                            UiText { textFormat: Text.PlainText; text: "My notes"; color: Commons.Color.popups.text; font.pixelSize: root.theme.caption; font.bold: true }
                            Repeater {
                                model: root.notesTyped
                                delegate: RowLayout {
                                    id: typedRow
                                    required property var modelData
                                    required property int index
                                    property bool editing: false
                                    objectName: "typedNote" + index
                                    width: parent.width
                                    spacing: Style.spacing.xs
                                    UiText {
                                        visible: !typedRow.editing
                                        Layout.fillWidth: true
                                        textFormat: Text.PlainText
                                        wrapMode: Text.Wrap
                                        text: (typedRow.modelData.t === null || typedRow.modelData.t === undefined ? "after" : root.client.fmtTime(typedRow.modelData.t)) + " \u00b7 " + typedRow.modelData.text
                                        color: Commons.Color.popups.text
                                        font.pixelSize: root.theme.body
                                    }
                                    Input {
                                        objectName: "typedEdit" + typedRow.index
                                        visible: typedRow.editing
                                        Layout.fillWidth: true
                                        ts: root.theme.ts
                                        accessibleName: "Edit note"
                                        onVisibleChanged: { if (visible) { text = typedRow.modelData.text; forceActiveFocus(); selectAll(); } }
                                        onAccepted: { root.typedSend("notes.typed.edit", { id: typedRow.modelData.id, text: text.trim() }); typedRow.editing = false; }
                                        onActiveFocusChanged: { if (!activeFocus) typedRow.editing = false; }
                                        Keys.onEscapePressed: function(e) { typedRow.editing = false; e.accepted = true; }
                                    }
                                    IconButton { objectName: "typedEditButton" + typedRow.index; visible: !typedRow.editing; ts: root.theme.ts; text: "Edit"; Accessible.name: "Edit note"; onClicked: typedRow.editing = true }
                                    IconButton { objectName: "typedDelete" + typedRow.index; visible: !typedRow.editing; ts: root.theme.ts; text: "Delete"; Accessible.name: "Delete note"; onClicked: root.typedSend("notes.typed.delete", { id: typedRow.modelData.id }) }
                                }
                            }
                            Input {   // the daemon checks the length (in characters, not UTF-16 units)
                                id: typedAdd
                                objectName: "typedAdd"
                                width: parent.width
                                ts: root.theme.ts
                                placeholderText: "Add a note"
                                onAccepted: {
                                    var field = typedAdd, sent = text.trim(), meeting = root.selectedId;
                                    if (sent === "") return;
                                    root.typedSend("notes.typed.add", { meeting: meeting, text: sent }, function() { if (field.text.trim() === sent) field.text = ""; });
                                }
                                // A draft belongs to the meeting it was started in.
                                Connections { target: root; function onSelectedIdChanged() { typedAdd.text = ""; } }
                            }
                            UiText { objectName: "typedError"; visible: root.typedError !== ""; width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: root.typedError; color: Commons.Color.popups.text; font.pixelSize: root.theme.caption }
                        }
                        UiText {
                            objectName: "recapAttempt"
                            visible: root.recapStatus === "pending" || root.recapStatus === "failed" || root.recapStatus === "interrupted"
                            width: parent.width
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            text: root.recapStatus === "pending" ? "Writing notes…" : root.recapStatus === "interrupted" ? "Notes generation was interrupted." : (root.recapError || "Could not write the meeting notes.")
                            color: Commons.Color.popups.text
                            font.pixelSize: root.theme.body
                        }
                        Flow {
                            // Also for ready notes: Edit, Revert and Undo sit here (#151).
                            visible: root.notesBannerText !== "" || root.recapStatus === "failed" || root.recapStatus === "interrupted" || (root.notesPhase === "ready" && root.recapStatus === "ready") || root.notesAudio.kept === true || root.retranscribeStatus !== ""
                            width: parent.width
                            spacing: Style.spacing.xs
                            UiText {
                                objectName: "notesStale"
                                visible: root.notesBannerText !== ""
                                width: Math.min(implicitWidth, parent.width)
                                height: Math.max(root.theme.ctl, implicitHeight)
                                verticalAlignment: Text.AlignVCenter
                                textFormat: Text.PlainText
                                wrapMode: Text.Wrap
                                text: root.notesBannerText
                                color: Commons.Color.popups.text
                                opacity: root.theme.dim
                                font.italic: true
                                font.pixelSize: root.theme.caption
                            }
                            IconButton {
                                objectName: "regenerateNotes"
                                // An edit alone is not stale, so edited notes keep Regenerate (#151).
                                visible: root.editingMeeting === "" && (root.notesPhase === "ready" || root.notesPhase === "empty") && root.recapStatus !== "pending" && (!root.notesCaptureInterrupted || root.selectedHasLines) && (root.notesStale || root.notesEdited || root.recapStatus === "failed" || root.recapStatus === "interrupted" || root.notesCaptureInterrupted)
                                ts: root.theme.ts
                                text: (root.recapStatus === "failed" || root.recapStatus === "interrupted") ? "Retry" : (root.notes === "" ? "Generate notes" : "Regenerate")
                                bordered: true
                                enabled: !root.notesProcessing
                                opacity: enabled ? 1 : 0.5
                                tooltipText: root.notesProcessing ? "Notes are processing" : root.notesCaptureInterrupted ? "Write notes from the saved transcript" : "Write the notes again from the corrected transcript"
                                onClicked: {
                                    var meeting = root.selectedId;
                                    if (root.notesEdited) root.confirmRequested("Your edits will be replaced. You can undo this afterwards.", "Regenerate", function() { root.regenerate(true, meeting); }, null);
                                    else root.regenerate(false, meeting);
                                }
                            }
                            IconButton {
                                objectName: "editNotes"
                                visible: root.editingMeeting === "" && root.notesPhase === "ready" && root.recapStatus === "ready" && !root.notesProcessing
                                ts: root.theme.ts
                                text: "Edit"
                                bordered: true
                                tooltipText: "Correct the notes; search, Ask, agents and exports use your version"
                                onClicked: root.startEdit()
                            }
                            IconButton {
                                objectName: "revertNotes"
                                visible: root.editingMeeting === "" && root.notesCanRevert
                                ts: root.theme.ts
                                text: "Revert to generated"
                                bordered: true
                                tooltipText: "Replace your edits with the generated notes"
                                onClicked: { var meeting = root.selectedId; root.confirmRequested("Replace your edits with the generated notes?", "Revert", function() { root.restoreNotes("generated", meeting); }, null); }
                            }
                            IconButton {
                                objectName: "undoNotes"
                                visible: root.editingMeeting === "" && root.notesCanUndo
                                ts: root.theme.ts
                                text: "Undo"
                                bordered: true
                                tooltipText: "Bring back your edited notes"
                                onClicked: root.restoreNotes("edit", root.selectedId)
                            }
                            IconButton {
                                objectName: "deleteInterrupted"
                                visible: root.notesPhase === "empty" && root.notesCaptureInterrupted && !root.selectedHasLines && !!root.selectedSession
                                ts: root.theme.ts
                                text: "Delete"
                                bordered: true
                                tooltipText: "Delete this empty interrupted meeting"
                                onClicked: { if (root.selectedSession) root.deleteSession(root.selectedSession); }
                            }
                            IconButton {
                                objectName: "retranscribe"
                                visible: root.editingMeeting === "" && root.notesAudio.kept === true && root.notesAudio.complete === true && !root.notesSplit
                                ts: root.theme.ts
                                text: "Transcribe again…"
                                bordered: true
                                enabled: !root.notesProcessing && root.notesAudio.retranscribing !== true
                                opacity: enabled ? 1 : 0.5
                                tooltipText: "Transcribe the kept audio again with " + String(root.notesAudio.engine || "the speech engine")
                                onClicked: { var meeting = root.selectedId; root.confirmRequested(root.retranscribeWarning(), "Transcribe again", function() { root.retranscribe(meeting); }, null); }
                            }
                            IconButton {
                                objectName: "deleteAudio"
                                visible: root.editingMeeting === "" && root.notesAudio.kept === true
                                ts: root.theme.ts
                                text: "Delete audio"
                                bordered: true
                                enabled: root.notesAudio.retranscribing !== true
                                opacity: enabled ? 1 : 0.5
                                tooltipText: root.notesAudio.expires_at ? "Kept until " + new Date(Number(root.notesAudio.expires_at) * 1000).toLocaleString() + "; delete it now" : "Delete this meeting's kept audio now"
                                onClicked: { var meeting = root.selectedId; root.confirmRequested("Delete this meeting's kept audio? It cannot be transcribed again afterwards.", "Delete audio", function() { root.deleteAudio(meeting); }, null); }
                            }
                            UiText {
                                objectName: "splitNote"
                                visible: root.notesSplit
                                height: Math.max(root.theme.ctl, implicitHeight)
                                verticalAlignment: Text.AlignVCenter
                                textFormat: Text.PlainText
                                text: "Split from a longer recording"
                                color: Commons.Color.popups.text
                            }
                            UiText {
                                objectName: "audioNote"
                                visible: root.retranscribeStatus !== "" || (root.notesAudio.kept === true && root.notesAudio.complete !== true)
                                width: Math.min(implicitWidth, parent.width)
                                height: Math.max(root.theme.ctl, implicitHeight)
                                verticalAlignment: Text.AlignVCenter
                                textFormat: Text.PlainText
                                wrapMode: Text.Wrap
                                text: root.retranscribeStatus !== "" ? root.retranscribeStatus : "Audio was not kept for the whole meeting"
                                color: Commons.Color.popups.text
                                opacity: root.theme.dim
                                font.italic: true
                                font.pixelSize: root.theme.caption
                            }
                        }
                        UiText {
                            objectName: "notesProcessing"
                            visible: root.notesProcessing && root.notesPhase === "ready" && root.recapStatus !== "pending"
                            width: parent.width
                            textFormat: Text.PlainText
                            text: "Processing notes…"
                            color: Commons.Color.popups.text
                            opacity: root.theme.dim
                            font.italic: true
                            font.pixelSize: root.theme.caption
                        }
                        UiText {
                            objectName: "notesStateText"
                            visible: root.notesPhase !== "ready" && !(root.notesPhase === "empty" && (root.notesBannerText !== "" || root.recapStatus === "pending"))
                            width: parent.width
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            text: root.notesPhase === "loading" ? "Loading notes…" : (root.notesPhase === "empty" ? (root.notesProcessing ? "Processing notes…" : "No notes yet for this meeting.") : "Notes failed: " + root.notes)
                            color: Commons.Color.popups.text
                            opacity: root.theme.dim
                            font.pixelSize: root.theme.body
                        }
                        UiText {
                            objectName: "notesEditedMark"
                            visible: root.notesPhase === "ready" && root.notesEdited && root.editingMeeting === ""
                            width: parent.width
                            textFormat: Text.PlainText
                            text: "Edited"
                            color: Commons.Color.popups.text
                            opacity: root.theme.dim
                            font.italic: true
                            font.pixelSize: root.theme.caption
                        }
                        UiText {
                            visible: root.notesPhase === "ready" && root.editingMeeting === ""
                            width: parent.width
                            textFormat: Text.MarkdownText
                            wrapMode: Text.Wrap
                            text: root.capHeadings(root.notes)
                            color: Commons.Color.popups.text
                            font.pixelSize: root.theme.body
                        }
                        Field {   // the raw Markdown while editing (#151)
                            id: notesEditor
                            objectName: "notesEditor"
                            visible: root.editingMeeting !== "" && root.editingMeeting === root.selectedId
                            width: parent.width
                            Accessible.name: "Edit the notes"
                            readOnly: root.notesSaving
                            Keys.onEscapePressed: function(e) { root.cancelEdit(); if (e) e.accepted = true; }
                        }
                        Row {
                            visible: notesEditor.visible
                            spacing: Style.spacing.xs
                            IconButton { objectName: "saveNotes"; ts: root.theme.ts; text: root.notesSaving ? "Saving…" : "Save"; bordered: true; enabled: !root.notesSaving; tooltipText: "Save your edited notes"; onClicked: root.saveEdit() }
                            IconButton { objectName: "cancelNotes"; ts: root.theme.ts; text: "Cancel"; bordered: true; tooltipText: "Stop editing"; onClicked: root.cancelEdit() }
                        }
                        component Link: IconButton {   // m:ss that jumps to the line; plain time when there is none
                            id: lnk
                            required property var meeting
                            property string line: ""
                            property real at: 0
                            ts: root.theme.ts
                            text: root.client.fmtTime(at)
                            bordered: true
                            enabled: line !== ""
                            tooltipText: "Open the transcript at this moment"
                            onClicked: root.openHit({ meeting: lnk.meeting, id: lnk.line })
                        }
                        component Heading: UiText {
                            width: parent.width
                            textFormat: Text.PlainText
                            color: Commons.Color.popups.text
                            font.pixelSize: root.theme.body
                            font.bold: true
                            topPadding: Style.spacing.md
                        }
                        Heading { visible: (root.notesPhase === "ready" || root.notesPhase === "empty") && root.notesChunks.length > 0; text: "Timeline" }
                        Repeater {
                            model: (root.notesPhase === "ready" || root.notesPhase === "empty") ? root.notesChunks : []
                            Row {
                                id: crow
                                required property var modelData
                                required property int index
                                objectName: "chunk" + index
                                width: notesText.width
                                spacing: Style.spacing.xs
                                Link { objectName: "chunkLink" + crow.index; meeting: root.selectedId; line: String(crow.modelData.line || ""); at: crow.modelData.t0; text: root.client.fmtTime(crow.modelData.t0) + "\u2013" + root.client.fmtTime(crow.modelData.t1) }
                                UiText { width: parent.width - x - Style.spacing.xs; x: 0; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: String(crow.modelData.body || ""); color: Commons.Color.popups.text; font.pixelSize: root.theme.body }
                            }
                        }
                        Heading { visible: (root.notesPhase === "ready" || root.notesPhase === "empty") && root.meetingItems.length > 0; text: "Items" }
                        Component {
                            id: itemCmp
                            Row {
                                id: irow
                                required property var modelData
                                required property int index
                                objectName: (irow.modelData.minor === true ? "minorItem" : "item") + index
                                width: notesText.width
                                spacing: Style.spacing.xs
                                Link { objectName: "itemLink" + irow.index; visible: irow.modelData.t0 !== null && irow.modelData.t0 !== undefined; meeting: root.selectedId; line: String(irow.modelData.line || ""); at: Number(irow.modelData.t0) || 0 }
                                Column {
                                    width: parent.width - x - Style.spacing.xs
                                    UiText { width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: [irow.modelData.text, irow.modelData.owner, irow.modelData.due].filter(function(x) { return x; }).join(" \u00b7 "); color: Commons.Color.popups.text; font.pixelSize: root.theme.body }
                                    IconButton {   // where an agent filed the item (#133), on its own line so the text keeps its width
                                        objectName: "filed" + irow.index
                                        visible: !!irow.modelData.filed
                                        ts: root.theme.ts; text: "Filed \u2197"; tooltipText: String(irow.modelData.filed || "")
                                        onClicked: root.client.openLink(irow.modelData.filed)
                                    }
                                }
                            }
                        }
                        Repeater { model: (root.notesPhase === "ready" || root.notesPhase === "empty") ? root.meetingItems.filter(function(i) { return !i.minor; }) : []; delegate: itemCmp }
                        IconButton {   // minor actions (a passing mention): collapsed until asked for
                            objectName: "minorToggle"
                            visible: (root.notesPhase === "ready" || root.notesPhase === "empty") && root.minorItems.length > 0
                            ts: root.theme.ts; text: (root.minorOpen ? "\u25be " : "\u25b8 ") + "Mentioned (" + root.minorItems.length + ")"; Accessible.name: "Mentioned (" + root.minorItems.length + ")"
                            tooltipText: "Actions that were only mentioned in passing"
                            onClicked: root.minorOpen = !root.minorOpen
                        }
                        Repeater { model: root.minorOpen && (root.notesPhase === "ready" || root.notesPhase === "empty") ? root.minorItems : []; delegate: itemCmp }
                        Heading { visible: (root.notesPhase === "ready" || root.notesPhase === "empty") && root.meetingBookmarks.length > 0; text: "Bookmarks" }
                        Repeater {
                            model: (root.notesPhase === "ready" || root.notesPhase === "empty") ? root.meetingBookmarks : []
                            Row {
                                id: brow
                                required property var modelData
                                required property int index
                                objectName: "bookmark" + index
                                width: notesText.width
                                spacing: Style.spacing.xs
                                Link { objectName: "bookmarkLink" + brow.index; meeting: root.selectedId; line: String(brow.modelData.line || ""); at: brow.modelData.t0 }
                                UiText { width: parent.width - x - Style.spacing.xs; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: (String(brow.modelData.speaker || "") !== "" ? brow.modelData.speaker + ": " : "") + brow.modelData.text; color: Commons.Color.popups.text; font.pixelSize: root.theme.body }
                            }
                        }
                        BorderSurface {
                            objectName: "speakersCard"
                            visible: root.selectedId !== "" && root.meetingSpeakerStats.length > 0
                            width: notesText.width
                            height: spkCol.implicitHeight + root.theme.padY * 2
                            radius: root.theme.radius
                            color: Qt.alpha(Commons.Color.accent, 0.12)
                            borderSpec: Border.localOrSurfaceSpec("popups", "border", Commons.Color.popups.border, Commons.Color.popups.border, Style.normalBorderWidth)
                            Column {
                                id: spkCol
                                x: root.theme.padX; y: root.theme.padY
                                width: parent.width - root.theme.padX * 2
                                spacing: Style.space(4)
                                UiText { textFormat: Text.PlainText; text: "Speakers"; color: Commons.Color.popups.text; font.pixelSize: root.theme.caption; font.bold: true }
                                Repeater {
                                    model: root.meetingSpeakerStats
                                    RowLayout {
                                        id: spkRow
                                        required property var modelData
                                        required property int index
                                        objectName: "speakerStat" + index
                                        width: parent.width
                                        spacing: root.theme.gap
                                        UiText {
                                            Layout.fillWidth: true
                                            textFormat: Text.PlainText
                                            elide: Text.ElideRight
                                            mayCut: true
                                            text: String(spkRow.modelData.label || spkRow.modelData.speaker_key || "Speaker")
                                            color: Commons.Color.popups.text
                                            font.pixelSize: root.theme.body
                                            font.bold: true
                                        }
                                        UiText {
                                            textFormat: Text.PlainText
                                            text: root.client.fmtTime(spkRow.modelData.seconds) + " \u00b7 " + Number(spkRow.modelData.turns || 0) + (Number(spkRow.modelData.turns || 0) === 1 ? " turn" : " turns")
                                            color: Commons.Color.popups.text
                                            opacity: root.theme.dim
                                            font.pixelSize: root.theme.caption
                                        }
                                    }
                                }
                            }
                        }
                        Heading { visible: (root.notesPhase === "ready" || root.notesPhase === "empty") && root.meetingShots.length > 0; text: "Screenshots" }
                        Repeater {
                            model: (root.notesPhase === "ready" || root.notesPhase === "empty") ? root.meetingShots : []
                            Column {
                                id: srow2
                                required property var modelData
                                required property int index
                                objectName: "shot" + index
                                width: notesText.width
                                spacing: Style.spacing.xs
                                Flow {
                                    width: parent.width
                                    spacing: Style.spacing.xs
                                    IconButton {
                                        objectName: "shotOpen" + srow2.index
                                        ts: root.theme.ts
                                        text: root.client.fmtTime(Number(srow2.modelData.time)) + (srow2.modelData.automatic ? " \u00b7 automatic" : " \u00b7 manual")
                                        bordered: true
                                        tooltipText: "Show or hide this screenshot"
                                        onClicked: root.toggleShot(srow2.modelData)
                                    }
                                    IconButton {
                                        objectName: "shotDelete" + srow2.index
                                        ts: root.theme.ts
                                        text: "Delete"
                                        bordered: true
                                        onClicked: root.confirmRequested("Delete this screenshot? It is removed from the meeting and its export folder. Copies already synced elsewhere are not.", "Delete", function() { var id = srow2.modelData.id; root.client.send("screenshots.delete", { id: id }, function(r) { if (root.shotOpen === String(id)) { root.shotOpen = ""; root.shotData = ""; } if (!r.ok) root.exportStatus = String(r.error || "Delete failed."); else if (r.data && r.data.export_error) root.exportStatus = String(r.data.export_error); root.fetchShots(root.selectedId); }); }, null)
                                    }
                                }
                                Image {
                                    objectName: "shotImage" + srow2.index
                                    visible: root.shotOpen === String(srow2.modelData.id) && root.shotData !== ""
                                    width: parent.width
                                    height: visible ? width * implicitHeight / Math.max(1, implicitWidth) : 0
                                    fillMode: Image.PreserveAspectFit
                                    source: visible ? root.shotData : ""
                                    Accessible.role: Accessible.Graphic
                                    Accessible.name: "Screenshot preview"
                                }
                            }
                        }
                        IconButton {
                            objectName: "openTranscript"
                            visible: (root.notesPhase === "ready" || root.notesPhase === "empty")
                            ts: root.theme.ts
                            text: "Open transcript"
                            bordered: true
                            tooltipText: "Restore this meeting and show its transcript"
                            onClicked: root.openMeeting(root.selectedId)
                        }
                        IconButton {
                            objectName: "meetingRecipes"
                            visible: (root.notesPhase === "ready" || root.notesPhase === "empty") && root.recipes.length > 0
                            enabled: !root.client.recording || root.selectedId === root.client.currentMeeting
                            ts: root.theme.ts
                            text: "Recipes"
                            bordered: true
                            active: root.recipesOpen
                            tooltipText: enabled ? "Run a saved prompt on this meeting" : "Stop recording to run a recipe on another meeting"
                            onClicked: root.recipesOpen = !root.recipesOpen
                        }
                        Flow {
                            visible: root.recipesOpen
                            width: parent.width
                            spacing: Style.spacing.xs
                            Repeater {
                                model: root.recipesOpen ? root.recipes : []
                                IconButton {
                                    required property var modelData
                                    required property int index
                                    objectName: "meetingRecipe" + index
                                    ts: root.theme.ts
                                    text: String(modelData.name)
                                    tooltipText: "Run on this meeting"
                                    onClicked: root.runRecipeOn(root.selectedId, modelData)
                                }
                            }
                        }
                    }
                }
            }
        }

        component Field: TextArea {
            id: fld
            wrapMode: TextEdit.Wrap
            color: Commons.Color.popups.text
            font.family: Style.font.family
            font.pixelSize: root.theme.body
            background: BorderSurface {
                color: Style.controlFill(fld.activeFocus, fld.hovered, Commons.Color.foreground, Commons.Color.accent)
                borderSpec: Border.controlSpec(fld.activeFocus ? "focus" : (fld.hovered ? "hover-cursor" : "normal"), Commons.Color.foreground, Commons.Color.accent)
                radius: Style.cornerRadius
            }
        }
        component Hint: UiText {
            width: parent.width
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Commons.Color.popups.text
            opacity: root.theme.dim
            font.pixelSize: root.theme.caption
        }

        Row {
            visible: root.tab === "profiles"
            width: parent.width; height: parent.height - y
            spacing: Style.spacing.md
            Column {   // list + New
                width: Math.max(Style.space(150) * root.theme.ts, parent.width * 0.38); height: parent.height
                spacing: Style.spacing.xs
                ListView {
                    width: parent.width; height: Math.min(contentHeight, parent.height - newBtn.height - parent.spacing)   // New sits right under the list
                    clip: true
                    model: root.profiles.filter(function(p) { return root.match(p.name); })
                    delegate: IconButton {
                        required property var modelData
                        ts: root.theme.ts
                        leftAlign: true
                        width: ListView.view.width
                        elidable: true
                        text: (modelData.selected ? "\u25cf  " : "") + modelData.name
                        tooltipText: modelData.selected ? "In use" : ""
                        Accessible.name: modelData.name + (modelData.selected ? ", in use" : "")
                        active: root.cur && root.cur.name === modelData.name
                        onClicked: { root.selName = modelData.name; root.client.send("profiles.select", { name: modelData.name }, root.reload); }
                    }
                }
                IconButton { id: newBtn; ts: root.theme.ts; text: "New"; onClicked: root.newProfile() }
            }
            ScrollView {
                id: editor
                visible: root.cur !== null
                width: parent.width - parent.children[0].width - parent.spacing; height: parent.height
                contentWidth: availableWidth
                clip: true
                Column {
                    width: editor.availableWidth
                    spacing: Style.spacing.xs
                    RowLayout {
                        width: parent.width
                        spacing: root.theme.gap
                        Input { id: nameField; objectName: "profileName"; accessibleName: "Profile name"; ts: root.theme.ts; Layout.fillWidth: true; Layout.alignment: Qt.AlignVCenter }
                        IconButton { ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter; text: "Rename"; enabled: root.cur !== null && nameField.text.trim() !== "" && nameField.text !== root.cur.name; opacity: enabled ? 1 : 0.5
                            onClicked: { var n = nameField.text.trim(), o = root.cur.name; root.selName = n; root.client.send("profiles.rename", { name: o, new_name: n }, root.reload); } }
                        IconButton { objectName: "deleteProfile"; ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter; text: "Delete"; onClicked: { var p = root.cur; root.confirmRequested("Delete the profile \"" + p.name + "\"? Its about-me, meeting brief and " + (p.documents || []).length + " attached document(s) are removed.", "Delete", function() { root.client.send("profiles.delete", { name: p.name }, root.reload); root.selName = ""; }, null); } }
                    }
                    UiText { textFormat: Text.PlainText; text: "About me"; color: Commons.Color.popups.text; font.bold: true; font.pixelSize: root.theme.body }
                    Hint { text: "Your role and experience; used in every answer." }
                    Field { id: aboutText; Accessible.name: "About me"; width: parent.width; height: Math.round(Style.space(64) * root.theme.ts) }
                    UiText { textFormat: Text.PlainText; text: "Meeting brief"; color: Commons.Color.popups.text; font.bold: true; font.pixelSize: root.theme.body }
                    Hint { text: "What this meeting is about (role, company, agenda)." }
                    Field { id: briefText; Accessible.name: "Meeting brief"; width: parent.width; height: Math.round(Style.space(64) * root.theme.ts) }
                    IconButton { ts: root.theme.ts; text: "Save"; onClicked: root.saveProfile() }
                    UiText { textFormat: Text.PlainText; text: "Documents"; color: Commons.Color.popups.text; font.bold: true; font.pixelSize: root.theme.body; topPadding: Style.spacing.xs }
                    Hint { text: "CV, job description, runbooks (PDF, text, markdown). Newest first in the prompt." }
                    Repeater {
                        model: root.cur ? (root.cur.documents || []) : []
                        RowLayout {
                            id: drow
                            required property var modelData
                            width: parent.width
                            spacing: root.theme.gap
                            UiText {
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                mayCut: true
                                text: drow.modelData.name + "  ·  " + drow.modelData.chars + " chars"
                                color: Commons.Color.popups.text
                                font.pixelSize: root.theme.body
                            }
                            IconButton { ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter; text: "Remove"; onClicked: root.client.send("profiles.detach", { name: root.cur.name, id: drow.modelData.id }, root.reload) }
                        }
                    }
                    IconButton { ts: root.theme.ts; text: "Attach"; onClicked: attachDialog.open() }
                    UiText { textFormat: Text.PlainText; text: "Project folder"; color: Commons.Color.popups.text; font.bold: true; font.pixelSize: root.theme.body; topPadding: Style.spacing.xs }
                    Hint { text: "Docs and code that answers, notes and recipes look things up in. Secrets and ignored files are skipped; matching text goes to your AI provider." }
                    RowLayout {
                        width: parent.width
                        spacing: root.theme.gap
                        UiText {
                            objectName: "projectFolderState"
                            Layout.fillWidth: true
                            Layout.alignment: Qt.AlignVCenter
                            textFormat: Text.PlainText
                            elide: Text.ElideMiddle
                            mayCut: true
                            text: root.folderText(root.cur)
                            color: Commons.Color.popups.text
                            font.pixelSize: root.theme.body
                        }
                        IconButton { objectName: "chooseProjectFolder"; ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter; text: "Choose…"; onClicked: projectFolderDialog.open() }
                        IconButton { objectName: "clearProjectFolder"; ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter; visible: !!(root.cur && root.cur.project_folder); text: "Clear"; onClicked: root.setProjectFolder("") }
                    }
                    UiText { textFormat: Text.PlainText; text: "Watch rules"; color: Commons.Color.popups.text; font.bold: true; font.pixelSize: root.theme.body; topPadding: Style.spacing.xs }
                    Hint { text: "Alert locally when a transcript line matches words or a regex (no AI call)." }
                    Repeater {
                        model: root.watchRules
                        BorderSurface {
                            id: wrule
                            required property var modelData
                            required property int index
                            objectName: "watchRule" + index
                            width: editor.availableWidth
                            height: wcol.implicitHeight + root.theme.padY * 2
                            radius: root.theme.radius
                            color: Qt.alpha(Commons.Color.foreground, 0.06)
                            borderSpec: Border.localOrSurfaceSpec("popups", "border", Commons.Color.popups.border, Commons.Color.popups.border, Style.normalBorderWidth)
                            Column {
                                id: wcol
                                x: root.theme.padX; y: root.theme.padY
                                width: parent.width - root.theme.padX * 2
                                spacing: Style.spacing.xs
                                RowLayout {
                                    width: parent.width
                                    spacing: root.theme.gap
                                    Input {
                                        objectName: "watchWords" + wrule.index
                                        accessibleName: "Watch words"
                                        ts: root.theme.ts
                                        Layout.fillWidth: true
                                        placeholderText: "Words (comma-separated)"
                                        text: String(wrule.modelData.words || "")
                                        onTextChanged: if (text !== String(wrule.modelData.words || "")) root.updateWatchRule(wrule.index, "words", text)
                                    }
                                    IconButton {
                                        objectName: "watchRemove" + wrule.index
                                        ts: root.theme.ts
                                        text: "Remove"
                                        onClicked: {
                                            var next = root.watchRules.slice();
                                            next.splice(wrule.index, 1);
                                            root.watchRules = next;
                                        }
                                    }
                                }
                                Input {
                                    objectName: "watchPattern" + wrule.index
                                    accessibleName: "Watch pattern"
                                    ts: root.theme.ts
                                    width: parent.width
                                    placeholderText: "Regex pattern (optional)"
                                    text: String(wrule.modelData.pattern || "")
                                    onTextChanged: if (text !== String(wrule.modelData.pattern || "")) root.updateWatchRule(wrule.index, "pattern", text)
                                }
                                Flow {
                                    width: parent.width
                                    spacing: Style.spacing.xs
                                    Repeater {
                                        model: ["info", "warning", "critical"]
                                        IconButton {
                                            required property string modelData
                                            objectName: "watchSeverity" + wrule.index + "_" + modelData
                                            ts: root.theme.ts
                                            text: modelData
                                            active: String(wrule.modelData.severity || "info") === modelData
                                            onClicked: root.updateWatchRule(wrule.index, "severity", modelData)
                                        }
                                    }
                                }
                                Input {
                                    objectName: "watchMessage" + wrule.index
                                    accessibleName: "Alert message"
                                    ts: root.theme.ts
                                    width: parent.width
                                    placeholderText: "Alert message"
                                    text: String(wrule.modelData.message || "")
                                    onTextChanged: if (text !== String(wrule.modelData.message || "")) root.updateWatchRule(wrule.index, "message", text)
                                }
                                Input {
                                    objectName: "watchSuggestion" + wrule.index
                                    accessibleName: "Alert suggestion"
                                    ts: root.theme.ts
                                    width: parent.width
                                    placeholderText: "Suggestion (optional)"
                                    text: String(wrule.modelData.suggestion || "")
                                    onTextChanged: if (text !== String(wrule.modelData.suggestion || "")) root.updateWatchRule(wrule.index, "suggestion", text)
                                }
                            }
                        }
                    }
                    Row {
                        spacing: Style.spacing.xs
                        IconButton {
                            objectName: "watchAdd"
                            ts: root.theme.ts
                            enabled: root.watchReady
                            text: "Add rule"
                            onClicked: {
                                var next = root.watchRules.slice();
                                next.push({ words: "", pattern: "", severity: "info", message: "", suggestion: "" });
                                root.watchRules = next;
                            }
                        }
                        IconButton {
                            objectName: "watchSave"
                            ts: root.theme.ts
                            enabled: root.watchReady
                            text: "Save rules"
                            onClicked: root.saveWatchRules()
                        }
                    }
                    UiText { objectName: "watchError"; visible: root.watchError !== ""; width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: root.watchError; color: Commons.Color.popups.text; font.pixelSize: root.theme.caption }
                    UiText { objectName: "watchSaved"; visible: root.watchSaved !== ""; width: parent.width; textFormat: Text.PlainText; text: root.watchSaved; color: Commons.Color.popups.text; opacity: root.theme.dim; font.pixelSize: root.theme.caption }
                }
            }
            FolderDialog {
                id: projectFolderDialog
                onVisibleChanged: root.pickerShown("profileFolder", visible)
                onAccepted: root.setProjectFolder(decodeURIComponent(String(selectedFolder).replace(/^file:\/\//, "")))
            }
            FileDialog {
                id: attachDialog
                onVisibleChanged: root.pickerShown("profileAttach", visible)
                nameFilters: ["Documents (*.pdf *.txt *.md)"]
                onAccepted: {
                    var p = decodeURIComponent(String(selectedFile).replace(/^file:\/\//, ""));
                    root.client.send("profiles.attach", { name: root.cur.name, path: p }, function(r) { if (!r.ok) root.error = String(r.error); root.reload(); });
                }
            }
        }

        CandidateTab {
            id: candTab
            visible: root.tab === "candidate"
            client: root.client
            theme: root.theme
            onConfirmRequested: function(message, label, yes, options) { root.confirmRequested(message, label, yes, options); }
            width: parent.width; height: parent.height - y
        }

        Column {
            visible: root.tab === "prompts"
            width: parent.width; height: parent.height - y
            spacing: Style.spacing.xs
            Flow {   // which mode (the names of the mode picker)
                width: parent.width
                spacing: Style.spacing.xs
                Repeater {
                    model: root.promptModes
                    IconButton { ts: root.theme.ts; required property var modelData; text: modelData.name; active: !root.recipesView && root.promptMode === modelData.value; onClicked: { root.recipesView = false; root.promptMode = modelData.value; } }
                }
                IconButton { objectName: "recipesSection"; ts: root.theme.ts; text: "Recipes"; active: root.recipesView; tooltipText: "Saved prompts you run on a meeting"; onClicked: root.recipesView = true }
            }
            ScrollView {   // Recipes (#129): list, editor, New recipe, Restore defaults; scrolls for a long prompt or list
                id: recipesScroll
                visible: root.recipesView
                width: parent.width; height: parent.height - y
                contentWidth: availableWidth
                Column {
                    width: recipesScroll.availableWidth
                    spacing: Style.spacing.xs
                    Hint { text: "Type / in the question box to run one, or use Recipes on a meeting's page." }
                    Flow {
                        width: parent.width
                        spacing: Style.spacing.xs
                        Repeater {
                            model: root.recipes
                            IconButton { required property var modelData; required property int index; objectName: "recipeItem" + index; ts: root.theme.ts; text: String(modelData.name); active: root.recipeSel === modelData.id; onClicked: root.editRecipe(modelData) }
                        }
                        IconButton { objectName: "recipeNew"; ts: root.theme.ts; text: "New recipe"; active: root.recipeSel === -1; onClicked: root.editRecipe(null) }
                    }
                    Input { id: recipeName; objectName: "recipeName"; ts: root.theme.ts; width: parent.width; placeholderText: "Name" }
                    TextArea {
                        id: recipePrompt
                        objectName: "recipePrompt"
                        width: parent.width
                        height: Math.max(implicitHeight, root.theme.ctl * 4)
                        Accessible.name: "Recipe prompt"
                        placeholderText: "What to ask about the meeting"
                        wrapMode: TextEdit.Wrap
                        color: Commons.Color.popups.text
                        font.family: Style.font.family
                        font.pixelSize: root.theme.body
                        background: BorderSurface {
                            color: Style.controlFill(recipePrompt.activeFocus, recipePrompt.hovered, Commons.Color.foreground, Commons.Color.accent)
                            borderSpec: Border.controlSpec(recipePrompt.activeFocus ? "focus" : (recipePrompt.hovered ? "hover-cursor" : "normal"), Commons.Color.foreground, Commons.Color.accent)
                            radius: Style.cornerRadius
                        }
                    }
                    Flow {
                        width: parent.width
                        spacing: Style.spacing.xs
                        IconButton { objectName: "recipeSave"; ts: root.theme.ts; text: "Save"; onClicked: root.recipeSend("recipes.save", root.recipeSel >= 0 ? { id: root.recipeSel, name: recipeName.text, prompt: recipePrompt.text } : { name: recipeName.text, prompt: recipePrompt.text }, function(d) { if (d && d.id !== undefined) root.recipeSel = d.id; }) }
                        IconButton { objectName: "recipeShowPrompt"; ts: root.theme.ts; text: "Show prompt"; visible: root.recipeSel >= 0; onClicked: root.showPromptRequested("recipe", root.recipeSel) }
                        IconButton { objectName: "recipeDelete"; ts: root.theme.ts; text: "Delete"; visible: root.recipeSel >= 0; onClicked: root.recipeSend("recipes.delete", { id: root.recipeSel }, function() { root.editRecipe(null); }) }
                        IconButton { objectName: "recipesReset"; ts: root.theme.ts; text: "Restore defaults"; tooltipText: "Put back the shipped recipes; your own stay"; onClicked: root.recipeSend("recipes.reset", {}, function() { root.editRecipe(null); }) }   // the editor may hold text the reset replaced
                    }
                    UiText { objectName: "recipeError"; visible: root.recipeError !== ""; width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: "Error: " + root.recipeError; color: Commons.Color.popups.text; font.pixelSize: root.theme.caption }
                }
            }
            Flow {   // which prompt; a second row, so each row has one active button
                visible: !root.recipesView
                width: parent.width
                spacing: Style.spacing.xs
                Repeater {
                    model: root.promptKinds
                    IconButton { ts: root.theme.ts; required property var modelData; text: modelData.name; active: root.promptKind === modelData.value; onClicked: root.promptKind = modelData.value }
                }
            }
            Hint { visible: !root.recipesView; text: root.kindHelp[root.promptKind] || "" }
            ScrollView {
                visible: !root.recipesView
                width: parent.width; height: parent.height - y - promptBtns.height - parent.spacing
                TextArea {
                    id: promptText
                    Accessible.name: "Prompt text"
                    wrapMode: TextEdit.Wrap
                    color: Commons.Color.popups.text
                    font.family: Style.font.family
                    font.pixelSize: root.theme.body
                    background: BorderSurface {
                        color: Style.controlFill(promptText.activeFocus, promptText.hovered, Commons.Color.foreground, Commons.Color.accent)
                        borderSpec: Border.controlSpec(promptText.activeFocus ? "focus" : (promptText.hovered ? "hover-cursor" : "normal"), Commons.Color.foreground, Commons.Color.accent)
                        radius: Style.cornerRadius
                    }
                }
            }
            Flow {
                id: promptBtns
                visible: !root.recipesView
                width: parent.width
                spacing: Style.spacing.xs
                IconButton { ts: root.theme.ts; text: "Save"; onClicked: root.client.send("prompts.set", { mode: root.promptMode, kind: root.promptKind, text: promptText.text }) }
                IconButton { objectName: "promptShowPreview"; ts: root.theme.ts; text: "Show prompt"; visible: (root.promptKind === "live_answer" || root.promptKind === "recap") && root.promptMode === String(root.client.settings.meeting_mode || "general"); tooltipText: "The full prompt as the current meeting mode sends it"; onClicked: root.showPromptRequested(root.promptKind === "recap" ? "recap" : "live", null) }
                IconButton { ts: root.theme.ts; text: "Reset to default"; onClicked: root.client.send("prompts.reset", { mode: root.promptMode, kind: root.promptKind }, function() { root.loadPrompt(); }) }
            }
        }

        ListView {
            visible: root.tab === "providers" && root.provMode === ""
            width: parent.width; height: parent.height - y
            clip: true
            spacing: Style.spacing.xs
            model: root.providers.filter(function(p) { return !p.custom && root.match(p.name || p.id); })
            header: Column {
                width: ListView.view ? ListView.view.width : parent.width
                spacing: Style.spacing.xs
                bottomPadding: Style.spacing.sm
                Rectangle {   // the daemon's one-time notice (the removed Gemini key)
                    visible: root.client.providerNotice !== ""
                    width: parent.width
                    height: visible ? pn.implicitHeight + root.theme.padY * 2 : 0
                    radius: root.theme.radius
                    color: Qt.alpha(Commons.Color.accent, 0.12)
                    RowLayout {
                        id: pn
                        x: root.theme.padX; y: root.theme.padY
                        width: parent.width - root.theme.padX * 2
                        spacing: root.theme.gap
                        UiText { Layout.fillWidth: true; Layout.alignment: Qt.AlignVCenter; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: root.client.providerNotice; color: Commons.Color.popups.text; font.pixelSize: root.theme.body }
                        IconButton { objectName: "noticeDismiss"; ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter; text: "Got it"; bordered: true; onClicked: root.client.providerNotice = "" }
                    }
                }
                RowLayout {
                    width: parent.width
                    height: root.theme.ctl
                    spacing: root.theme.gap
                    UiText {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        textFormat: Text.PlainText
                        text: "Your providers"
                        color: Commons.Color.popups.text
                        font.pixelSize: root.theme.body
                        font.bold: true
                    }
                    IconButton {
                        objectName: "addProvider"
                        ts: root.theme.ts
                        Layout.alignment: Qt.AlignVCenter
                        text: "Add provider"
                        bordered: true
                        onClicked: root.openPresetList()
                    }
                }
                Repeater {
                    model: root.providers.filter(function(p) { return p.custom === true && root.match(p.name || p.id); })
                    Column {
                        id: cprow
                        required property var modelData
                        readonly property var usedBy: ["chat_provider", "live_provider", "speech_provider"].filter(function(k) { return String(root.client.settings[k] || "") === cprow.modelData.id; })
                        readonly property bool removeLocked: usedBy.some(function(k) { return root.client.isLocked(k); })
                        width: parent.width
                        spacing: Style.spacing.xs
                        bottomPadding: Style.spacing.xs
                        RowLayout {
                            width: parent.width
                            height: root.theme.ctl
                            spacing: root.theme.gap
                            UiText {
                                objectName: "customProviderName"
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                mayCut: true
                                text: cprow.modelData.name || cprow.modelData.id
                                color: Commons.Color.popups.text
                                font.pixelSize: root.theme.body
                                font.bold: true
                            }
                            IconButton {
                                objectName: "useProvider"
                                ts: root.theme.ts
                                Layout.alignment: Qt.AlignVCenter
                                text: cprow.modelData.kind === "speech" ? "Use for speech" : "Use for chat"
                                enabled: !root.client.isLocked(cprow.modelData.kind === "speech" ? "speech_provider" : "chat_provider")
                                opacity: enabled ? 1 : 0.5
                                onClicked: root.client.setSetting(cprow.modelData.kind === "speech" ? "speech_provider" : "chat_provider", cprow.modelData.id)
                            }
                            IconButton {
                                objectName: "editProvider"
                                ts: root.theme.ts
                                Layout.alignment: Qt.AlignVCenter
                                text: "Edit"
                                onClicked: root.openEditProvider(cprow.modelData)
                            }
                            IconButton {
                                objectName: "removeProvider"
                                ts: root.theme.ts
                                Layout.alignment: Qt.AlignVCenter
                                text: "Remove"
                                enabled: !cprow.removeLocked
                                opacity: enabled ? 1 : 0.5
                                onClicked: {
                                    var p = cprow.modelData;
                                    root.confirmRequested("Remove \"" + (p.name || p.id) + "\"?", "Remove", function() {
                                        root.client.send("providers.remove", { id: p.id }, function(r) {
                                            if (!r.ok) root.error = String(r.error || "request failed");
                                            root.load();
                                        });
                                    }, null);
                                }
                            }
                        }
                        UiText {
                            objectName: "customProviderMeta"
                            width: parent.width
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            text: (cprow.modelData.kind === "speech" ? "Speech" : "Chat") + "  ·  " + String(cprow.modelData.model || "") + "  ·  " + root.endpointHost(cprow.modelData.endpoint) + "  ·  " + (cprow.modelData.requires_key === false ? "on this computer" : (cprow.modelData.has_key ? "key set" : "no key")) + (cprow.usedBy.length ? "  ·  in use for " + cprow.usedBy.map(function(k) { return k === "speech_provider" ? "speech" : (k === "live_provider" ? "live answers" : "chat"); }).join(", ") : "") + (cprow.removeLocked ? "  ·  set in Nix, so it cannot be removed" : "")
                            color: Commons.Color.popups.text
                            opacity: root.theme.dim
                            font.pixelSize: root.theme.caption
                        }
                    }
                }
                PanelSeparator { width: parent.width }
            }
            delegate: Column {   // the provider and its Models button; a key row if it takes one; then its status and, when not ready, the fix
                id: prow
                required property var modelData
                readonly property var st: root.status[modelData.id] || null
                width: ListView.view.width
                spacing: Style.spacing.xs
                bottomPadding: Style.spacing.sm
                RowLayout {
                    width: parent.width
                    height: root.theme.ctl
                    spacing: root.theme.gap
                    UiText {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        text: prow.modelData.name || prow.modelData.id
                        color: Commons.Color.popups.text
                        font.pixelSize: root.theme.body
                        font.bold: true
                    }
                    IconButton { ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter;
                        text: "Models"
                        onClicked: { root.modelsFor = prow.modelData.id; root.client.send("models.list", { provider: prow.modelData.id }, function(r) { if (r.provider !== undefined && r.provider !== root.modelsFor) return; root.modelsText = r.ok ? (r.data || []).join(", ") : "Error: " + r.error; }); }
                    }
                }
                RowLayout {   // the key: only for a provider that takes one (Antigravity, the CLIs and local Ollama have none)
                    visible: prow.modelData.requires_key !== false
                    width: parent.width
                    height: root.theme.ctl
                    spacing: root.theme.gap
                    Input {
                        id: keyField
                        objectName: "apiKey"
                        accessibleName: "API key for " + (prow.modelData.name || prow.modelData.id)
                        ts: root.theme.ts
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        echoMode: TextInput.Password
                        placeholderText: prow.modelData.has_key ? "API key (set; type a new one to replace it)" : "API key"
                    }
                    IconButton { ts: root.theme.ts; Layout.alignment: Qt.AlignVCenter;
                        text: "Set key"
                        enabled: keyField.text !== ""
                        opacity: enabled ? 1 : 0.5
                        onClicked: { root.client.send("settings.set", { key: "api_key", provider: prow.modelData.id, value: keyField.text }); keyField.text = ""; root.load(); }
                    }
                }
                UiText {   // ready / not installed / not logged in / no key
                    width: parent.width
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    text: prow.st ? "Status: " + (root.stateLabels[prow.st.state] || prow.st.state) + (prow.st.state === "ready" || !prow.st.login ? "" : ". To fix, run:") : ""
                    visible: text !== ""
                    color: Commons.Color.popups.text
                    opacity: root.theme.dim
                    font.pixelSize: root.theme.caption
                }
                CommandRow {   // the fix, to copy; a ready provider needs none
                    visible: prow.st !== null && prow.st.state !== "ready" && !!prow.st.login
                    width: parent.width
                    theme: root.theme
                    cmd: prow.st ? String(prow.st.login) : ""
                }
            }
            footer: UiText { text: root.modelsText; width: parent.width; wrapMode: Text.Wrap; textFormat: Text.PlainText; color: Commons.Color.popups.text; font.pixelSize: root.theme.caption }
        }

        ScrollView {
            id: presetScroll
            visible: root.tab === "providers" && root.provMode === "presets"
            width: parent.width; height: parent.height - y
            contentWidth: availableWidth
            clip: true
            Column {
                width: presetScroll.availableWidth
                spacing: Style.spacing.xs
                RowLayout {
                    width: parent.width
                    height: root.theme.ctl
                    spacing: root.theme.gap
                    IconButton {
                        objectName: "presetBack"
                        ts: root.theme.ts
                        Layout.alignment: Qt.AlignVCenter
                        text: "Back"
                        onClicked: { root.error = ""; root.provMode = ""; }
                    }
                    UiText {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        textFormat: Text.PlainText
                        text: "Choose a preset"
                        color: Commons.Color.popups.text
                        font.pixelSize: root.theme.body
                        font.bold: true
                    }
                }
                UiText {
                    textFormat: Text.PlainText
                    text: "Chat"
                    color: Commons.Color.popups.text
                    font.pixelSize: root.theme.body
                    font.bold: true
                    topPadding: Style.spacing.xs
                }
                Repeater {
                    model: root.presets.filter(function(p) { return p.kind === "chat" && root.match(p.name); })
                    IconButton {
                        required property var modelData
                        objectName: "preset-" + modelData.preset
                        ts: root.theme.ts
                        leftAlign: true
                        width: parent.width
                        elidable: true
                        text: modelData.name + (modelData.local ? "  ·  on this computer" : "") + "  ·  " + modelData.model
                        onClicked: root.openPresetForm(modelData)
                    }
                }
                UiText {
                    textFormat: Text.PlainText
                    text: "Speech"
                    color: Commons.Color.popups.text
                    font.pixelSize: root.theme.body
                    font.bold: true
                    topPadding: Style.spacing.xs
                }
                Repeater {
                    model: root.presets.filter(function(p) { return p.kind === "speech" && root.match(p.name); })
                    IconButton {
                        required property var modelData
                        objectName: "preset-" + modelData.preset
                        ts: root.theme.ts
                        leftAlign: true
                        width: parent.width
                        elidable: true
                        text: modelData.name + (modelData.local ? "  ·  on this computer" : "") + "  ·  " + modelData.model
                        onClicked: root.openPresetForm(modelData)
                    }
                }
            }
        }

        ScrollView {
            id: formScroll
            visible: root.tab === "providers" && root.provMode === "form"
            width: parent.width; height: parent.height - y
            contentWidth: availableWidth
            clip: true
            Column {
                width: formScroll.availableWidth
                spacing: Style.spacing.xs
                RowLayout {
                    width: parent.width
                    height: root.theme.ctl
                    spacing: root.theme.gap
                    IconButton {
                        objectName: "formBack"
                        ts: root.theme.ts
                        Layout.alignment: Qt.AlignVCenter
                        text: "Back"
                        onClicked: { root.error = ""; root.testMessage = ""; root.provMode = root.editId !== "" ? "" : "presets"; }
                    }
                    UiText {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        textFormat: Text.PlainText
                        text: root.editId !== "" ? "Edit provider" : "Add provider"
                        color: Commons.Color.popups.text
                        font.pixelSize: root.theme.body
                        font.bold: true
                    }
                }
                UiText { textFormat: Text.PlainText; text: "Name"; color: Commons.Color.popups.text; font.bold: true; font.pixelSize: root.theme.body }
                Input {
                    id: provName
                    objectName: "providerName"
                    accessibleName: "Provider name"
                    ts: root.theme.ts
                    width: parent.width
                    placeholderText: "Provider name"
                }
                UiText { textFormat: Text.PlainText; text: "Endpoint"; color: Commons.Color.popups.text; font.bold: true; font.pixelSize: root.theme.body }
                Input {
                    id: provEndpoint
                    objectName: "providerEndpoint"
                    accessibleName: "Endpoint"
                    ts: root.theme.ts
                    width: parent.width
                    placeholderText: "https://..."
                }
                UiText { textFormat: Text.PlainText; text: "Model"; color: Commons.Color.popups.text; font.bold: true; font.pixelSize: root.theme.body }
                Input {
                    id: provModel
                    objectName: "providerModel"
                    accessibleName: "Model"
                    ts: root.theme.ts
                    width: parent.width
                    placeholderText: "Model id"
                }
                Column {
                    visible: root.formNeedsKey
                    width: parent.width
                    spacing: Style.spacing.xs
                    UiText { textFormat: Text.PlainText; text: "API key"; color: Commons.Color.popups.text; font.bold: true; font.pixelSize: root.theme.body }
                    Input {
                        id: provKey
                        objectName: "providerKey"
                        accessibleName: "API key"
                        ts: root.theme.ts
                        width: parent.width
                        echoMode: TextInput.Password
                        placeholderText: root.editId !== "" ? "Leave empty to keep the saved key" : "API key"
                    }
                }
                RowLayout {
                    width: parent.width
                    height: root.theme.ctl
                    spacing: root.theme.gap
                    IconButton {
                        objectName: "testProvider"
                        ts: root.theme.ts
                        Layout.alignment: Qt.AlignVCenter
                        text: root.testingProvider ? "Testing…" : "Test connection"
                        bordered: true
                        enabled: !root.testingProvider
                        opacity: enabled ? 1 : 0.5
                        onClicked: root.testProvider()
                    }
                    IconButton {
                        objectName: "saveProvider"
                        ts: root.theme.ts
                        Layout.alignment: Qt.AlignVCenter
                        text: "Save"
                        bordered: true
                        onClicked: root.saveProvider()
                    }
                    Item { Layout.fillWidth: true }
                }
                UiText {
                    objectName: "testMessage"
                    visible: root.testMessage !== ""
                    width: parent.width
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    text: root.testMessage
                    color: Commons.Color.popups.text
                    font.pixelSize: root.theme.caption
                }
            }
        }

        CallState { id: callState }
        Hint {   // no state file 30 s after start: nothing detects calls
            visible: root.tab === "settings" && callState.missing   // the Column skips it while hidden
            text: "Call detection is off: enable the meeting-mode plugin (omarchy plugin enable nixarchy.meeting-mode --section center)."
        }

        ListView {
            visible: root.tab === "settings"
            width: parent.width; height: parent.height - y
            clip: true
            model: root.found
            header: root.settingsHeader
            delegate: RowLayout {   // label left, control right, both centred on the row
                id: srow
                required property var modelData
                width: ListView.view.width
                height: Math.max(root.theme.ctl, implicitHeight) + Style.spacing.sm
                spacing: root.theme.gap
                UiText {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignVCenter
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    // #154: an on switch that cannot work yet says why.
                    text: root.client.lockedLabel(srow.modelData.key, root.labelOverrides[srow.modelData.key] || srow.modelData.label || srow.modelData.key)
                        + (srow.modelData.key === "gmail_drafts" && srow.modelData.value === true && root.client.state.gmail_drafts_ready !== true ? " — gog is not installed or not signed in" : "")
                        + (srow.modelData.key === "voice_commands" ? ". Commands need about 1.5 seconds of clear speech. In testing, about 1 in 20 commands from the enrolled speaker were missed." : "")
                    color: Commons.Color.popups.text
                    font.pixelSize: root.theme.body
                }
                Item {
                    Layout.preferredWidth: Math.round(Style.space(220) * root.theme.ts)
                    Layout.preferredHeight: root.theme.ctl
                    Layout.alignment: Qt.AlignVCenter
                    Check {
                        objectName: srow.modelData.key === "export_meetings" ? "exportMeetingsToggle" : srow.modelData.key === "keep_audio" ? "keepAudioToggle" : "settingToggle"
                        ts: root.theme.ts
                        accessibleName: String(srow.modelData.label || srow.modelData.key)
                        enabled: !root.client.isLocked(srow.modelData.key) && (srow.modelData.key !== "voice_commands" || (root.client.voice.enrolled === true && root.client.voice.paused !== true))
                        visible: typeof srow.modelData.value === "boolean"
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        checked: srow.modelData.value === true
                        onToggled: {
                            var key = srow.modelData.key;
                            // Turning keeping off deletes every meeting's kept audio (#131).
                            if (key === "keep_audio" && srow.modelData.value === true) {
                                root.confirmRequested("Stop keeping meeting audio and delete all audio kept so far?", "Delete audio", function() { root.client.setSetting(key, false); root.search(); }, null);
                                return;
                            }
                            root.client.setSetting(key, !srow.modelData.value); root.search();
                        }
                    }
                    RowLayout {
                        visible: srow.modelData.key === "export_folder"
                        anchors.fill: parent
                        spacing: root.theme.gap
                        UiText {
                            objectName: "exportFolderField"
                            Layout.fillWidth: true
                            Layout.alignment: Qt.AlignVCenter
                            textFormat: Text.PlainText
                            elide: Text.ElideMiddle
                            mayCut: true
                            text: String(srow.modelData.value || "") || "Not set"
                            color: Commons.Color.popups.text
                            font.pixelSize: root.theme.body
                        }
                        IconButton {
                            objectName: "exportFolderChange"
                            ts: root.theme.ts
                            Layout.alignment: Qt.AlignVCenter
                            text: "Change…"
                            enabled: !root.client.isLocked("export_folder")
                            opacity: enabled ? 1 : 0.5
                            onClicked: { root.exportAfterPick = null; exportFolderDialog.open(); }
                        }
                    }
                    Input {
                        objectName: "settingField"
                        accessibleName: String(srow.modelData.label || srow.modelData.key)
                        ts: root.theme.ts
                        enabled: !root.client.isLocked(srow.modelData.key)
                        visible: typeof srow.modelData.value !== "boolean" && srow.modelData.key !== "export_folder"
                        anchors.fill: parent
                        text: String(srow.modelData.value)
                        onEditingFinished: root.client.setSetting(srow.modelData.key, typeof srow.modelData.value === "number" ? Number(text) : text)
                    }
                }
            }
        }
        FolderDialog {
            id: exportFolderDialog
            onVisibleChanged: root.pickerShown("exportFolder", visible)
            onAccepted: {
                var p = decodeURIComponent(String(selectedFolder).replace(/^file:\/\//, ""));
                root.setExportFolder(p);
            }
        }
    }
}
