pragma ComponentBehavior: Bound
// qmllint disable missing-property
// ^ qs.Commons / qs.Ui expose nested QtObjects (Style.spacing, Color.popups) the linter cannot type
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs
import Quickshell
import Quickshell.Wayland
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Meeting AI overlay: transcript, streamed answer, follow-ups, selectors and
// the question box. `omarchy-shell meetingai toggle` opens it.
Item {
    id: root

    property var shell: null
    property var manifest: null
    property bool opened: false
    onOpenedChanged: { BarState.overlayOpen = root.opened; if (root.opened) { BarState.answerUnseen = false; root.loadRecipes(); } }
    property bool library: false
    property bool setupDismissed: false
    property string seriesError: ""
    property bool autoShotsAsked: false   // the privacy confirmation is shown once per shell session
    property string autoShotsNotice: ""
    onLibraryChanged: { backend.libraryOpen = root.library; if (!root.library && !root.compact) Qt.callLater(function() { composer.focusInput(); }); }
    property string previewText: ""

    // MarkdownText ignores linkColor and paints links web-blue; inline HTML keeps the theme accent.
    function themedLinks(md) {
        var c = String(Commons.Color.accent);
        return String(md).replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, '<a href="$2"><span style="color:' + c + '">$1</span></a>');
    }
    property var providers: []
    property var models: []
    property bool noContext: false
    property real now: Date.now()
    property bool transcriptOpen: true
    property bool nowOpen: true
    readonly property bool tList: root.transcriptOpen && backend.transcript.count > 0   // an empty or collapsed transcript gives its room to NOW
    readonly property bool tEmpty: root.transcriptOpen && backend.transcript.count === 0 && !root.panel   // nothing to list: NOW sits right under the hint line
    readonly property string status: backend.answering ? "Writing" : backend.now.error ? "Failed" : backend.now.body !== "" ? "Ready" : "Listening"

    readonly property string pluginId: String((root.manifest && root.manifest.id) || "nixarchy.meetingai")
    // popups.background carries the theme alpha; the overlay must not show what is behind it.
    readonly property color solid: Qt.rgba(Commons.Color.popups.background.r, Commons.Color.popups.background.g, Commons.Color.popups.background.b, 1)
    readonly property string elapsed: {
        var st = backend.state;
        var end = st.paused === true && st.paused_at ? st.paused_at : root.now;   // frozen while paused, like the bar
        var t = Math.max(0, Math.floor((end - (st.since || end) - (Number(st.paused_ms) || 0)) / 1000));
        var p = function(n) { return (n < 10 ? "0" : "") + n; };
        return Math.floor(t / 3600) + ":" + p(Math.floor(t / 60) % 60) + ":" + p(t % 60);
    }
    readonly property real ts: backend.textScale
    Theme { id: metrics; ts: root.ts }   // the one metric: control height, padding, radius, font sizes
    readonly property bool team: backend.settings.meeting_mode === "team_meeting"
    readonly property bool iv: backend.settings.meeting_mode === "interviewer"
    readonly property bool panel: root.team || root.iv || root.briefOpen || root.itemsOpen   // the card above NOW: Items (team / voice command), Question bank (interviewer) or the brief (#130)
    property string itemsFilter: ""
    property bool itemsOpen: false
    property string toastText: ""
    property string voiceCmdError: ""
    property bool promptPreviewOpen: false
    property string promptPreviewTitle: ""
    property string promptPreviewSystem: ""
    property string promptPreviewUser: ""
    property string promptPreviewError: ""
    property bool promptPreviewLoading: false
    property int promptPreviewSeq: 0
    readonly property string seriesId: String(backend.state.series || "")
    readonly property string meetingId: String(backend.state.meeting || "")
    readonly property int transcriptCount: backend.transcript.count
    property bool lastOpen: false
    property var lastTime: null   // last_time.get reply for the current series
    function loadLastTime() {
        if (root.briefOpen) return;   // the brief's own, privacy-filtered last time stays
        const seq = ++root.lastSeq;
        root.lastTime = null;
        if (root.team && root.seriesId !== "") backend.send("last_time.get", { series: root.seriesId }, function(r) { if (r.ok && seq === root.lastSeq && !root.briefOpen) root.lastTime = r.data; });
    }
    // The pre-meeting brief (#130): opened from its notification with the event's key.
    property bool briefOpen: false
    property var brief: null      // brief.get's reply; {} while it loads
    property int lastSeq: 0       // a reply only lands if no newer request (or the brief) came since
    function openBrief(key) {
        root.library = false;
        root.briefOpen = true;   // ItemsPanel shows the brief's drawer itself; the user's Last time toggle is left alone
        root.brief = {};
        root.lastTime = null;
        const seq = ++root.lastSeq;
        backend.send("brief.get", { key: key }, function(r) {
            if (seq !== root.lastSeq || !root.briefOpen) return;
            root.brief = r.ok && r.data ? r.data : { event: null, series: null, last: null };
            root.lastTime = root.brief.last || null;
        });
    }
    function closeBrief() { root.briefOpen = false; root.brief = null; root.loadLastTime(); }
    onTeamChanged: loadLastTime()
    onSeriesIdChanged: loadLastTime()
    onMeetingIdChanged: { loadLastTime(); root.itemsFilter = ""; root.itemsOpen = false; }
    property var liveModels: []
    // Compact view (#138): only the Now card, top right, on a card-sized surface that takes no keyboard focus.
    readonly property bool compact: backend.settings.overlay_compact === true
    // Compared with the stored value, not `compact`: a request before settings load must still be written.
    function setCompact(on) { if (backend.settings.overlay_compact !== on) { root.live = null; backend.setSetting("overlay_compact", on); } }
    function toggleCompact() { root.setCompact(!root.compact); }
    // Card geometry. Settings overlay_x/y/w/h, or compact_x/y/w/h in compact (-1 = default), persist it; `live` overrides while dragging.
    readonly property string geomKey: root.compact ? "compact_" : "overlay_"
    readonly property real minW: root.compact ? 300 : 520
    readonly property real minH: root.compact ? 140 : 420
    readonly property real edgeGap: Style.space(40)
    property var live: null
    // The area the card moves in: the window in full; the screen in compact, where the window is only the card.
    property real winW: 1200
    property real winH: 800
    onCompactChanged: win.syncArea()
    function clamp(v, lo, hi) { return Math.max(lo, Math.min(hi, v)); }
    readonly property var geom: {
        var s = backend.settings, r = root.live, k = root.geomKey, c = root.compact;
        var mw = Math.max(root.minW, root.winW - root.edgeGap * 2), mh = Math.max(root.minH, root.winH - root.edgeGap * 2);
        // compact's default grows with the text size, so a larger text still leaves room for the answer
        var w = r ? r.w : (Number(s[k + "w"]) > 0 ? Number(s[k + "w"]) : Math.min(mw, c ? Style.space(420) * root.ts : Style.space(900)));
        var h = r ? r.h : (Number(s[k + "h"]) > 0 ? Number(s[k + "h"]) : Math.min(mh, c ? Style.space(220) * root.ts : Style.space(760)));
        w = root.clamp(w, root.minW, mw); h = root.clamp(h, root.minH, mh);
        var x = r ? r.x : (Number(s[k + "x"]) >= 0 ? Number(s[k + "x"]) : c ? root.winW - w - root.edgeGap : (root.winW - w) / 2);
        var y = r ? r.y : (Number(s[k + "y"]) >= 0 ? Number(s[k + "y"]) : c ? root.edgeGap : (root.winH - h) / 2);
        return { x: root.clamp(x, 0, Math.max(0, root.winW - w)), y: root.clamp(y, 0, Math.max(0, root.winH - h)), w: w, h: h };
    }
    property var grab: null
    // Pointer positions arrive in window coordinates; in compact the window moves with the card, so add its offset.
    function screenPt(gx, gy) { return root.compact ? { x: gx + win.margins.left, y: gy + win.margins.top } : { x: gx, y: gy }; }
    function beginGrab(gx, gy) { var p = root.screenPt(gx, gy); root.grab = { gx: p.x, gy: p.y, r: root.geom }; }
    // edges: any of "l" "r" "t" "b"; "m" moves
    function dragTo(edges, gx, gy) {
        var g = root.grab, o = g.r, p = root.screenPt(gx, gy), dx = p.x - g.gx, dy = p.y - g.gy;
        var mw = Math.max(root.minW, root.winW - root.edgeGap * 2), mh = Math.max(root.minH, root.winH - root.edgeGap * 2);
        var n = { x: o.x, y: o.y, w: o.w, h: o.h };
        if (edges === "m") { n.x = o.x + dx; n.y = o.y + dy; }
        if (edges.indexOf("r") >= 0) n.w = root.clamp(o.w + dx, root.minW, mw);
        if (edges.indexOf("b") >= 0) n.h = root.clamp(o.h + dy, root.minH, mh);
        if (edges.indexOf("l") >= 0) { n.w = root.clamp(o.w - dx, root.minW, mw); n.x = o.x + o.w - n.w; }
        if (edges.indexOf("t") >= 0) { n.h = root.clamp(o.h - dy, root.minH, mh); n.y = o.y + o.h - n.h; }
        root.live = n;
    }
    function endGrab() {   // persist on release, not on every move
        var g = root.live;
        root.grab = null;
        if (!g) return;
        var k = root.geomKey;
        backend.setSetting(k + "x", Math.round(g.x)); backend.setSetting(k + "y", Math.round(g.y));
        backend.setSetting(k + "w", Math.round(g.w)); backend.setSetting(k + "h", Math.round(g.h));
        root.live = null;
    }
    function resetGeom() { var k = root.geomKey; ["x", "y", "w", "h"].forEach(function(e) { backend.setSetting(k + e, -1); }); }
    readonly property string profileName: {
        var p = backend.profiles.filter(function(q) { return q.selected; });
        return p.length ? String(p[0].name) : "";
    }
    readonly property var paces: ["Fast", "Balanced", "Relaxed"]

    Client { id: backend }
    Timer { running: root.opened && backend.recording; interval: 1000; repeat: true; triggeredOnStart: true; onTriggered: root.now = Date.now() }
    Timer { id: noteClear; interval: 4000; onTriggered: composer.noteStatus = "" }
    Timer { id: toastTimer; interval: 5000; onTriggered: root.toastText = "" }
    function showToast(msg) {
        root.toastText = String(msg || "");
        if (root.toastText !== "") toastTimer.restart();
    }
    function openPromptPreview(kind, recipeId) {
        var seq = ++root.promptPreviewSeq;
        root.promptPreviewOpen = true;
        root.promptPreviewLoading = true;
        root.promptPreviewError = "";
        root.promptPreviewSystem = "";
        root.promptPreviewUser = "";
        root.promptPreviewTitle = kind === "recap" ? "Recap prompt" : kind === "live" ? "Live prompt" : "Recipe prompt";
        var args = { kind: String(kind) };
        if (recipeId !== undefined && recipeId !== null && recipeId !== "") args.recipe = recipeId;
        backend.send("prompts.preview", args, function(r) {
            if (seq !== root.promptPreviewSeq) return;
            root.promptPreviewLoading = false;
            if (r.ok && r.data) {
                root.promptPreviewSystem = String(r.data.system || "");
                root.promptPreviewUser = String(r.data.user || "");
            } else {
                root.promptPreviewError = String(r.error || "Could not load prompt.");
            }
        });
    }

    function open(payloadJson) {
        var wasOpen = root.opened;
        if (!wasOpen) root.pickers = ({});   // a picker whose close never came cannot keep it lowered
        root.opened = true;
        root.setupDismissed = false;
        var p = {};
        try { p = JSON.parse(payloadJson || "{}") || {}; } catch (e) { p = {}; }
        // The compact key toggles an open overlay and opens a closed one in compact; asking for a surface means full.
        var meeting = p.meeting !== undefined && p.meeting !== null && p.meeting !== "";
        const brief = p.view === "brief" && !backend.recording;   // never over a recording
        if (typeof p.library === "string" || meeting || brief) root.setCompact(false);
        else if (p.compact === true) root.setCompact(wasOpen ? !root.compact : true);
        if (typeof p.library === "string") root.showLibrary(p.library);
        else if (p.view === "answer") { root.library = false; root.nowOpen = true; }
        else if (brief) root.openBrief(String(p.key || ""));
        root.loadModels();
        if (meeting) root.showMeeting(String(p.meeting));
        else if (!root.compact) Qt.callLater(function() { composer.focusInput(); });
    }
    // Past meetings at one meeting's notes, whether or not it is in the loaded list.
    function showMeeting(id) { root.setCompact(false); root.showLibrary("restore"); lib.selectById(id); }

    // Hooks for tests/shots.sh.
    function openModelPicker() { root.setCompact(false); root.library = true; lib.tab = "settings"; }
    // The same tab fires no onTabChanged, so Meetings and Notes ready > Open refresh the list themselves (#146).
    function showLibrary(tab) { root.setCompact(false); var same = lib.tab === tab; root.library = true; lib.tab = tab; if (same && tab === "restore") lib.refreshSessions(); }
    function recordHook(consent) { backend.startRecording(consent); }
    function candidateHook(what) { lib.candidateHook(what); }
    function voiceHook(what) {
        if (what === "enroll") backend.enrollVoice();
        else if (what === "delete") backend.deleteVoice();
        else if (what === "pause") backend.setVoicePaused(!root.voicePaused);
    }
    readonly property bool voicePaused: backend.settings.voice_check_paused === true || backend.voice.paused === true
    function chooseExportFolder(path) {
        var m = backend.exportPromptMeeting;
        backend.exportPromptAnswered = true;
        backend.exportPromptMeeting = "";
        backend.setSetting("export_folder", path);
        if (m !== "") backend.send("meetings.export", { meeting: m });
    }
    function dismissExportPrompt() {
        backend.exportPromptAnswered = true;
        backend.exportPromptMeeting = "";
        backend.setSetting("export_meetings", false);
    }
    function exportFolderHook(path) { lib.setExportFolder(path); }
    function modeHook() { hdr.openPicker(); }   // tests/harness-live.qml opens the mode list for a crop
    function toggleAutoShots() {
        var st = backend.state.autoshots || {};
        if (st.on && st.paused !== "window_closed") { backend.send("autoshots.stop", {}); return; }   // paused: window closed -> press to re-bind
        var go = function() {
            root.autoShotsAsked = true;
            backend.send("autoshots.start", {}, function(r) { root.autoShotsNotice = r.ok ? "" : backend.plainError(r.error || "request failed"); });
        };
        if (root.autoShotsAsked) go();
        else root.ask("Automatic screenshots capture the meeting window only, even when it is hidden or covered. The export folder may sync elsewhere. Check that you may capture what others share.", "Start", go);
    }
    function ask(message, confirmText, yes, options) { confirm.ask(message, confirmText, yes, options); }   // the one confirmation dialog
    function focusProbe(next) {   // tests/keys.sh: what has the keyboard focus; next = do what Tab does first
        var w = card.Window.window;
        if (!w) return "no-window";
        if (next && w.activeFocusItem) { const n = w.activeFocusItem.nextItemInFocusChain(true); if (n) n.forceActiveFocus(Qt.TabFocusReason); }
        return String(w.activeFocusItem);
    }
    function focusStart() { card.forceActiveFocus(); }   // tests/keys.sh: Tab from the card, so the first stop is the header
    function dropDump() {   // tests/smoke.sh --drop: what the transcript holds after a reconnect
        const rows = [];
        for (let i = 0; i < backend.transcript.count; i++) rows.push(backend.transcript.get(i).who + "|" + backend.transcript.get(i).body);
        return JSON.stringify({ rows: rows, now: backend.now.body, error: backend.now.error || "", answering: backend.answering, connected: backend.connected, voice: backend.voice, voiceEnrolling: backend.voiceEnrolling, voiceError: backend.voiceError });
    }
    // The question box lives in the PanelWindow, which tests cannot walk to: they drive it through the overlay (tests/harness-lines.qml).
    function addChip(chip) { composer.addChip(chip); }
    function send() { composer.send(); }
    function escapePressed() {
        if (root.previewText !== "") root.previewText = "";
        else if (root.library) { if (!lib.back()) root.library = false; }
        else if (root.lastOpen) root.lastOpen = false;
        else root.close();
    }
    function geometryRoot() { return card; }   // tests/geometry.js walks this item
    function compactDump() {   // tests/harness-desktop.qml: the compact view's surface, focus and stored geometry (#138)
        var st = backend.settings, keys = ["x", "y", "w", "h"];
        return {
            compact: root.compact, opened: root.opened, library: root.library,
            anchors: [win.anchors.top, win.anchors.left, win.anchors.bottom, win.anchors.right], fullAnchors: win.anchors.bottom && win.anchors.right, winSize: [win.width, win.height], margins: [win.margins.left, win.margins.top],
            screen: [root.winW, root.winH], geom: root.geom, noFocus: win.WlrLayershell.keyboardFocus === WlrKeyboardFocus.None,
            maskIsCard: win.mask.item === card, scrim: win.contentItem.children.some(function(c) { return c.objectName === "scrim" && c.visible; }),
            answerRoom: compactNow.answerRoom, answerLine: metrics.nowBody, cardAlpha: card.color.a,
            layer: win.WlrLayershell.layer === WlrLayer.Bottom ? 1 : win.WlrLayershell.layer === WlrLayer.Overlay ? 3 : -1,
            focus: win.WlrLayershell.keyboardFocus === WlrKeyboardFocus.None ? "none" : "onDemand", shown: win.visible,
            compactKeys: keys.map(function(k) { return Number(st["compact_" + k]); }), overlayKeys: keys.map(function(k) { return Number(st["overlay_" + k]); })
        };
    }
    readonly property real ctl: metrics.ctl

    // File pickers open now, by name (#162). While any is open the overlay goes below ordinary
    // windows, where the picker is drawn, and takes no keys. A reopen clears it; a summon keeps it.
    property var pickers: ({})
    readonly property bool picking: Object.keys(root.pickers).length > 0
    function pickerSeen(name, shown) {
        var next = Object.assign({}, root.pickers);
        if (shown) next[name] = true; else delete next[name];
        root.pickers = next;
    }
    function close() {
        if (!root.opened) return;   // the shell's hide() calls close() back (#162)
        root.opened = false;
        if (root.shell && typeof root.shell.hide === "function") root.shell.hide(root.pluginId);
    }

    // Ctrl+= / Ctrl+- / Ctrl+0: text size; Ctrl+.: compact view. Also tests/harness-keys.qml.
    function ctrlKey(key) {
        if (key === Qt.Key_Period) root.setCompact(true);
        else if (key === Qt.Key_Equal || key === Qt.Key_Plus) root.bumpScale(10);
        else if (key === Qt.Key_Minus) root.bumpScale(-10);
        else if (key === Qt.Key_0) root.bumpScale(0);
        else return false;
        return true;
    }
    function bumpScale(delta) {
        var cur = Math.round(backend.textScale * 100);
        backend.setSetting("text_scale", delta === 0 ? 100 : Math.max(80, Math.min(160, cur + delta)));
    }

    // Each model list belongs to the provider picked above it. A reply for a provider that is no longer
    // picked is dropped; a failed list clears the dropdown and shows the error with the fix.
    readonly property string chatProvider: String(backend.settings.chat_provider || "")
    readonly property string liveProvider: String(backend.settings.live_provider || "")
    property string resetChat: ""   // set by setProvider: when this provider's list arrives, its first model replaces the old model
    property string resetLive: ""   // (a provider, not a flag: a settings echo can flip the provider back and forth before the list arrives)
    property string modelsError: ""
    property string liveModelsError: ""
    property var pstatus: ({})   // providers.status by id, for the fix shown under a failed list
    onChatProviderChanged: root.loadModelList(false, true)
    onLiveProviderChanged: root.loadModelList(true, true)

    property var recipes: []   // recipes.list, for the composer's "/" picker (#129)
    function loadRecipes() { backend.send("recipes.list", {}, function(r) { if (r.ok) root.recipes = r.data || []; }); }
    function loadModels() {
        backend.send("providers.list", {}, function(r) {
            if (!r.ok) return;
            root.providers = r.data || [];
            if (root.chatProvider.indexOf("custom-") === 0) root.loadModelList(false, false);
            if (root.liveProvider.indexOf("custom-") === 0) root.loadModelList(true, false);
        });
        root.loadModelList(false, false);
        root.loadModelList(true, false);
    }
    function loadModelList(live, clear) {
        var p = live ? root.liveProvider : root.chatProvider;
        if (clear) { if (live) { root.liveModels = []; root.liveModelsError = ""; } else { root.models = []; root.modelsError = ""; } }
        if (p === "") return;
        if (p.indexOf("custom-") === 0) {   // a custom endpoint has no model list: show the provider's own model
            var row = root.providers.filter(function(x) { return x.id === p; })[0];
            var own = row && row.model ? [String(row.model)] : [];
            if (live) { root.liveModels = own; root.resetLive = ""; } else { root.models = own; root.resetChat = ""; }
            return;
        }
        backend.send("models.list", { provider: p }, function(r) {
            if ((live ? root.liveProvider : root.chatProvider) !== p || (r.provider !== undefined && r.provider !== p)) return;
            var list = r.ok ? (r.data || []).map(String) : [], err = r.ok ? "" : String(r.error || "request failed"), reset = (live ? root.resetLive : root.resetChat) === p;
            if (reset) { if (live) root.resetLive = ""; else root.resetChat = ""; }
            if (live) { root.liveModels = list; root.liveModelsError = err; } else { root.models = list; root.modelsError = err; }
            if (!r.ok) backend.send("providers.status", {}, function(s) { if (s.ok) { var m = {}; (s.data || []).forEach(function(row) { m[row.id] = row; }); root.pstatus = m; } });
            else if (reset && list.length > 0) backend.setSetting(live ? "live_model" : "chat_model", list[0]);
        });
    }
    function fix(id) { var s = root.pstatus[id]; return s && s.state !== "ready" && s.login ? " Fix: " + s.login + "." : ""; }
    function setProvider(live, id) {   // the provider pickers, and tests/harness-providers.qml
        if (backend.isLocked(live ? "live_provider" : "chat_provider") || id === (live ? root.liveProvider : root.chatProvider)) return;
        if (live) root.resetLive = id; else root.resetChat = id;
        backend.setSetting(live ? "live_provider" : "chat_provider", id);
        backend.setSetting(live ? "live_model" : "chat_model", "");
    }
    function providerDump() {   // tests/harness-providers.qml
        return JSON.stringify({ chat: root.chatProvider, models: root.models, error: root.modelsError, fix: root.fix(root.chatProvider), model: String(backend.settings.chat_model || ""), live: root.liveProvider, liveModels: root.liveModels, liveError: root.liveModelsError, liveModel: String(backend.settings.live_model || "") });
    }

    function submit(text, chips, quote, app) {   // app: the app's own request, not typed text
        var files = chips.filter(function(c) { return c.kind === "file"; }).map(function(c) { return c.path; });
        var inline = chips.filter(function(c) { return c.kind === "text"; }).map(function(c) { return c.text; });
        var substituted = text === "" && !!quote;
        backend.ask([substituted ? "What does this mean, and what should I say?" : text].concat(inline).join("\n\n"), files, false, root.noContext, quote ? quote.line : "", substituted || app === true);
        if (quote) backend.quote = null;
    }

    function quick() { root.submit("What should I say?", [], null, true); }   // the button; tests/harness-lines.qml

    function pickSuggestion(n) {
        var t = backend.suggestions[n - 1];
        if (t !== undefined) root.submit(t, []);
    }

    function openRef(chip) {
        if (chip.kind === "text") root.previewText = chip.text;
        else backend.send("attachment.preview", { path: chip.path }, function(r) { root.previewText = r.ok ? String((r.data && r.data.text !== undefined) ? r.data.text : r.data) : r.error; });
    }

    Connections {
        target: backend
        function onConnectedChanged() { if (backend.connected) { root.loadModels(); root.loadRecipes(); } }
        function onRecipesChanged() { root.loadRecipes(); }
        function onProvidersChanged() { root.loadModels(); }
        function onRecordingChanged() { if (backend.recording && root.briefOpen) root.closeBrief(); }
        function onVoiceCommand(kind, line, meeting) {
            var label = kind === "bookmark" ? "Bookmarked line" : kind === "actions" ? "Showing Actions" : kind === "decisions" ? "Showing Decisions" : kind === "questions" ? "Showing Questions" : kind === "ask" ? "Sent to Ask" : "Voice command: " + kind;
            root.showToast(label);
            var map = { actions: "action", decisions: "decision", questions: "question" };
            if (map[kind]) {
                // asking for a surface means the full overlay, as open() does for the library or a meeting
                if (!root.opened) root.open("{}");
                if (root.compact) root.setCompact(false);
                root.itemsFilter = map[kind];
                root.briefOpen = false;
                root.itemsOpen = true;
                root.library = false;
            }
        }
        function onFallbackUsed(work, provider, model, failed, reason) {
            var w = work === "follow_ups" ? "Follow-ups" : work === "recap" ? "Recap" : work === "title" ? "Title" : work === "notes" ? "Notes" : (work || "AI");
            var target = model !== "" ? model : provider;
            var detail = failed !== "" ? failed + (reason !== "" ? ": " + reason : "") : reason;
            root.showToast(w + " switched to " + target + (detail !== "" ? " (" + detail + ")" : ""));
        }
    }

    PanelWindow { // qmllint disable uncreatable-type
        id: win
        visible: root.opened
        // Full: the whole screen (scrim, click outside to close). Compact: only the card, so a
        // no_screen_share layer rule (#144) hides the card and not the whole monitor.
        anchors { top: true; left: true; bottom: !root.compact; right: !root.compact }
        margins.top: root.compact ? root.geom.y : 0
        margins.left: root.compact ? root.geom.x : 0
        implicitWidth: root.compact ? root.geom.w : 0   // full is anchored to every edge; reading geom there would loop through winW
        implicitHeight: root.compact ? root.geom.h : 0
        color: "transparent"
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.namespace: "nixarchy-meetingai"
        WlrLayershell.layer: root.picking ? WlrLayer.Bottom : WlrLayer.Overlay
        WlrLayershell.keyboardFocus: root.compact || root.picking ? WlrKeyboardFocus.None : WlrKeyboardFocus.OnDemand

        // While recording the window only takes input over the card; clicks elsewhere reach the apps below.
        function syncArea() {
            if (!root.compact) { root.winW = width; root.winH = height; }
            else if (screen) { root.winW = screen.width; root.winH = screen.height; }
        }
        onWidthChanged: syncArea()
        onHeightChanged: syncArea()
        onScreenChanged: syncArea()
        Connections { target: win.screen; ignoreUnknownSignals: true; function onWidthChanged() { win.syncArea(); } function onHeightChanged() { win.syncArea(); } }
        mask: Region { item: backend.recording || root.compact ? card : full }
        Item { id: full; anchors.fill: parent }
        Rectangle { objectName: "scrim"; visible: !backend.recording && !root.compact; anchors.fill: parent; color: Commons.Color.menu.scrim }
        MouseArea { enabled: !backend.recording && !root.compact; anchors.fill: parent; onClicked: root.close() }

        BorderSurface {
            id: card
            x: root.compact ? 0 : root.geom.x; y: root.compact ? 0 : root.geom.y
            width: root.geom.w
            height: root.geom.h
            radius: metrics.radius
            color: root.compact ? Qt.alpha(root.solid, 0.55) : root.solid   // compact is frosted (#159); blur is layerRules.blur
            borderSpec: Border.localOrSurfaceSpec("popups", "border", Commons.Color.popups.border, Commons.Color.popups.border, Style.normalBorderWidth)
            focus: true
            // Escape closes one thing: a dialog or list (they take it themselves), the preview, the Library's narrow notes view, the Library, the Last time drawer, then the overlay
            Keys.onEscapePressed: root.escapePressed()
            Keys.onPressed: function(e) {
                if (e.modifiers & Qt.ControlModifier) { e.accepted = root.ctrlKey(e.key); return; }
                // 1/2/3 pick a suggestion only when nothing is being typed
                if (!root.library && composer.empty && e.key >= Qt.Key_1 && e.key <= Qt.Key_3 && !(e.modifiers & ~Qt.KeypadModifier)) {
                    root.pickSuggestion(e.key - Qt.Key_0);
                    e.accepted = true;
                }
            }

            MouseArea { anchors.fill: parent }

            Column {   // compact view: a thin header and the Now card
                id: compactView
                objectName: "compactView"
                visible: root.compact
                x: Style.spacing.md; y: Style.spacing.sm
                width: parent.width - Style.spacing.md * 2
                height: parent.height - Style.spacing.sm * 2
                spacing: Style.spacing.xs
                Item {
                    id: compactHeader
                    objectName: "compactHeader"
                    width: parent.width
                    height: metrics.ctl
                    MouseArea {   // drag to move; double-click resets the compact size and position
                        anchors.fill: parent
                        cursorShape: pressed ? Qt.ClosedHandCursor : Qt.ArrowCursor
                        onPressed: function(m) { var g = mapToItem(null, m.x, m.y); root.beginGrab(g.x, g.y); }
                        onPositionChanged: function(m) { if (pressed) { const g = mapToItem(null, m.x, m.y); root.dragTo("m", g.x, g.y); } }
                        onReleased: root.endGrab()
                        onDoubleClicked: { root.live = null; root.resetGeom(); }
                    }
                    UiText {
                        anchors.left: parent.left; anchors.right: compactButtons.left; anchors.rightMargin: Style.spacing.xs
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText; elide: Text.ElideRight
                        text: "Meeting AI" + (backend.recording ? " · " + root.elapsed : "")
                        color: Commons.Color.popups.text; opacity: metrics.dim; font.pixelSize: metrics.caption
                    }
                    Row {
                        id: compactButtons
                        anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
                        spacing: Style.spacing.xs
                        IconButton { objectName: "expandButton"; ts: metrics.ts; iconText: String.fromCodePoint(0xf0293); tooltipText: "Full view"; onClicked: root.setCompact(false) }
                        IconButton { objectName: "compactClose"; ts: metrics.ts; iconText: String.fromCodePoint(0xf0156); tooltipText: "Close"; onClicked: root.close() }
                    }
                }
                Row {   // live audio for each side while recording (#159)
                    id: compactMeters
                    objectName: "compactMeters"
                    visible: backend.recording
                    width: compactView.width
                    height: metrics.caption * 1.4
                    spacing: Style.spacing.sm
                    LevelMeter { daemon: backend; theme: metrics; side: "mic"; width: (compactMeters.width - compactMeters.spacing) / 2; height: compactMeters.height }
                    LevelMeter { daemon: backend; theme: metrics; side: "system"; width: (compactMeters.width - compactMeters.spacing) / 2; height: compactMeters.height }
                }
                NowCard {
                    id: compactNow
                    objectName: "compactNow"
                    daemon: backend
                    theme: metrics
                    status: root.status
                    themedLinks: root.themedLinks
                    open: true
                    collapsible: false
                    visible: backend.now.turn >= 0 || backend.answering || backend.now.body !== "" || !!backend.now.error
                    width: parent.width
                    height: parent.height - compactHeader.height - parent.spacing - (compactMeters.visible ? compactMeters.height + compactView.spacing : 0)
                }
                UiText {
                    objectName: "compactEmpty"
                    visible: !compactNow.visible
                    width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap
                    text: backend.recording ? "Listening…" : "No answer yet"
                    color: Commons.Color.popups.text; opacity: metrics.dim; font.pixelSize: metrics.body
                }
            }

            Column {
                visible: !root.compact
                x: Style.spacing.lg; y: Style.spacing.lg
                width: parent.width - Style.spacing.lg * 2
                height: parent.height - Style.spacing.lg * 2
                spacing: Style.spacing.md

                Header {
                    id: hdr
                    daemon: backend
                    theme: metrics
                    library: root.library
                    profileName: root.profileName
                    elapsed: root.elapsed
                    width: parent.width
                    onGrabBegan: function(gx, gy) { root.beginGrab(gx, gy); }
                    onGrabMoved: function(gx, gy) { root.dragTo("m", gx, gy); }
                    onGrabEnded: root.endGrab()
                    onResetRequested: { root.live = null; root.resetGeom(); }
                    onSettingsClicked: { root.library = !root.library; lib.tab = "settings"; }
                    onCompactClicked: root.setCompact(true)
                }
                Rectangle { width: parent.width; height: 1; color: Qt.alpha(Commons.Color.popups.border, 0.4) }

                UiText {   // only for a lost connection; every other failure shows where it happened
                    visible: !backend.connected
                    width: parent.width
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    text: "Error: not connected to the Meeting AI daemon. Retrying."
                    color: Commons.Color.popups.text
                    font.pixelSize: metrics.caption
                }

                SetupCard {
                    id: setup
                    daemon: backend
                    theme: metrics
                    width: parent.width
                    visible: needed && !root.setupDismissed && !root.library
                    onOpenProviders: root.showLibrary("providers")
                    onDismissed: root.setupDismissed = true
                }

                ConsentBanner {
                    daemon: backend
                    theme: metrics
                    width: parent.width
                }

                BorderSurface {   // first-time export folder prompt (once per session)
                    id: exportBanner
                    objectName: "exportCard"
                    visible: backend.exportPromptMeeting !== "" && !backend.isLocked("export_folder")
                    width: parent.width
                    height: expCol.implicitHeight + metrics.padY * 2
                    radius: metrics.radius
                    color: Qt.alpha(Commons.Color.foreground, 0.10)
                    borderSpec: Border.localOrSurfaceSpec("popups", "border", Commons.Color.popups.border, Commons.Color.popups.border, Style.normalBorderWidth)
                    Column {
                        id: expCol
                        x: metrics.padX; y: metrics.padY
                        width: parent.width - metrics.padX * 2
                        spacing: Style.space(6)
                        UiText { objectName: "exportCardTitle"; width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: "Save meeting notes to a folder?"; color: Commons.Color.popups.text; font.pixelSize: metrics.body; font.bold: true }
                        UiText { width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: "Notes, screenshots and attached documents are saved as plain files in a folder you choose."; color: Commons.Color.popups.text; opacity: metrics.dim; font.pixelSize: metrics.caption }
                        Row {
                            spacing: Style.spacing.xs
                            IconButton { objectName: "exportChoose"; ts: metrics.ts; text: "Choose folder…"; bordered: true; onClicked: exportPromptDialog.open() }
                            IconButton { objectName: "exportNotNow"; ts: metrics.ts; text: "Not now"; bordered: true; onClicked: root.dismissExportPrompt() }
                        }
                    }
                    FolderDialog {
                        id: exportPromptDialog
                        onVisibleChanged: root.pickerSeen("exportPrompt", visible)
                        onAccepted: {
                            var p = decodeURIComponent(String(selectedFolder).replace(/^file:\/\//, ""));
                            root.chooseExportFolder(p);
                        }
                    }
                }

                BorderSurface {   // watch rule alert (#182): dismissible banner colored by severity
                    id: watchBanner
                    objectName: "watchAlertBanner"
                    visible: backend.watchAlert !== null && !root.library
                    readonly property string sev: backend.watchAlert ? backend.watchAlert.severity : "info"
                    readonly property color sevColor: sev === "critical" ? "#e5484d" : sev === "warning" ? "#e5a000" : Commons.Color.accent
                    width: parent.width
                    height: watchRow.implicitHeight + metrics.padY * 2
                    radius: metrics.radius
                    color: Qt.alpha(sevColor, sev === "critical" ? 0.16 : sev === "warning" ? 0.14 : 0.12)
                    borderSpec: Border.localOrSurfaceSpec("popups", "border", sevColor, sevColor, Style.normalBorderWidth)
                    RowLayout {
                        id: watchRow
                        x: metrics.padX; y: metrics.padY
                        width: parent.width - metrics.padX * 2
                        spacing: metrics.gap
                        Column {
                            Layout.fillWidth: true
                            Layout.alignment: Qt.AlignVCenter
                            spacing: Style.space(2)
                            UiText {
                                objectName: "watchAlertMessage"
                                width: parent.width
                                textFormat: Text.PlainText
                                wrapMode: Text.Wrap
                                text: backend.watchAlert ? backend.watchAlert.message : ""
                                color: Commons.Color.popups.text
                                font.pixelSize: metrics.body
                                font.bold: true
                            }
                            UiText {
                                objectName: "watchAlertSuggestion"
                                visible: backend.watchAlert !== null && backend.watchAlert.suggestion !== ""
                                width: parent.width
                                textFormat: Text.PlainText
                                wrapMode: Text.Wrap
                                text: backend.watchAlert ? backend.watchAlert.suggestion : ""
                                color: Commons.Color.popups.text
                                opacity: metrics.dim
                                font.pixelSize: metrics.caption
                            }
                        }
                        IconButton { objectName: "watchAlertDismiss"; ts: metrics.ts; Layout.alignment: Qt.AlignVCenter; text: "Dismiss"; bordered: true; onClicked: backend.watchAlert = null }
                    }
                }

                BorderSurface {   // transient info toast (voice commands, fallback switches)
                    id: toastBanner
                    objectName: "toastBanner"
                    visible: root.toastText !== ""
                    width: parent.width
                    height: toastRow.implicitHeight + metrics.padY * 2
                    radius: metrics.radius
                    color: Qt.alpha(Commons.Color.accent, 0.12)
                    borderSpec: Border.localOrSurfaceSpec("popups", "border", Commons.Color.popups.border, Commons.Color.popups.border, Style.normalBorderWidth)
                    RowLayout {
                        id: toastRow
                        x: metrics.padX; y: metrics.padY
                        width: parent.width - metrics.padX * 2
                        spacing: metrics.gap
                        UiText {
                            objectName: "toastText"
                            Layout.fillWidth: true
                            Layout.alignment: Qt.AlignVCenter
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            text: root.toastText
                            color: Commons.Color.popups.text
                            font.pixelSize: metrics.body
                        }
                        IconButton { objectName: "toastDismiss"; ts: metrics.ts; Layout.alignment: Qt.AlignVCenter; text: "Dismiss"; bordered: true; onClicked: root.toastText = "" }
                    }
                }

                Library {
                    id: lib
                    settingsHeader: settingsControls
                    onConfirmRequested: function(message, label, yes, options) { root.ask(message, label, yes, options); }
                    onCloseRequested: root.library = false
                    onPickerShown: function(name, shown) { root.pickerSeen(name, shown); }
                    onShowPromptRequested: function(kind, recipeId) { root.openPromptPreview(kind, recipeId); }
                    visible: root.library
                    client: backend
                    theme: metrics
                    recipes: root.recipes
                    width: parent.width
                    height: parent.height - y
                }

                // Conversation: compact transcript (bottom-anchored, collapsible), the
                // pinned NOW panel, ASK NEXT, and the composer.
                Item {
                    id: convo
                    visible: !root.library
                    width: parent.width
                    height: parent.height - y

                    Composer {
                        id: composer
                        theme: metrics
                        onPickerShown: function(name, shown) { root.pickerSeen(name, shown); }
                        anchors.bottom: parent.bottom
                        width: parent.width
                        team: root.team
                        seriesList: backend.series
                        seriesId: root.seriesId
                        seriesLocked: backend.recording
                        seriesError: root.seriesError
                        onSeriesPicked: function(id) { backend.send("session.new", id === "" ? {} : { series: id }, function(r) { root.seriesError = r.ok ? "" : String(r.error); }); }
                        onSeriesCreated: function(name) { backend.send("series.create", { name: name }, function(r) { if (!r.ok) { root.seriesError = String(r.error); return; } backend.refreshSeries(); backend.send("session.new", { series: r.data.id }, function(r2) { root.seriesError = r2.ok ? "" : String(r2.error); }); }); }
                        captured: backend.state.capture === true
                        quote: backend.quote
                        onClearQuote: backend.quote = null
                        onClearCapture: backend.send("capture.clear", {})
                        onSubmit: function(text, chips) { root.submit(text, chips, backend.quote); }
                        onNote: function(text) {
                            backend.send("notes.typed.add", { text: text }, function(r) {
                                if (!r.ok) composer.restoreNote(text);
                                composer.noteStatus = !r.ok ? "Error: " + String(r.error) : (r.data.t === null || r.data.t === undefined) ? "Noted" : "Noted \u00b7 " + backend.fmtTime(r.data.t);
                                noteClear.restart();
                            });
                        }
                        onPreview: function(text) { root.previewText = text; }
                        onScreenshot: backend.send("screenshot.capture", { region: true })
                        onQuick: root.quick()
                        onPick: function(n) { root.pickSuggestion(n); }
                        recipes: root.recipes
                        recording: backend.recording
                        onRunRecipe: function(id, name) { backend.askCommand("recipes.run", { id: id }, name); }
                        onCatchUp: backend.askCommand("chat.catch_up", {}, "Catch me up")
                    }

                    Column {   // meeting language: sets speech, answers and notes for this meeting
                        id: langBox
                        anchors.bottom: composer.top
                        anchors.bottomMargin: Style.spacing.xs
                        width: parent.width
                        Select {
                            objectName: "meetingLanguage"
                            accessibleName: "Meeting language"
                            theme: metrics; width: Math.min(parent.width, 220)
                            value: String(backend.state.meeting_language || "")
                            options: {
                                var chosen = backend.state.meeting_language || "";
                                var shown = String(backend.state.meeting_language_label || "English");
                                // English means "no choice", so it shows what actually applies, such as a global language.
                                var list = (backend.state.languages || []).map(function(l) { return { value: l.code === "en" ? "" : l.code, label: l.code === "en" && chosen === "" ? shown : l.name }; });
                                // A restored meeting's language may not be one this engine offers.
                                if (chosen !== "" && !list.some(function(o) { return o.value === chosen; })) list.push({ value: chosen, label: shown });
                                return list;
                            }
                            triggerLabel: String(backend.state.meeting_language_label || "English")
                            onChanged: function(v) { backend.send("meeting.language.set", { language: v }); }
                        }
                        Row {
                            visible: backend.recording
                            spacing: Style.spacing.xs
                            Check { id: autoShotsCheck; objectName: "autoShots"; ts: metrics.ts; accessibleName: "Auto screenshots"; checked: !!(backend.state.autoshots && backend.state.autoshots.on); onToggled: root.toggleAutoShots() }
                            UiText {
                                anchors.verticalCenter: autoShotsCheck.verticalCenter
                                textFormat: Text.PlainText
                                text: { var a = backend.state.autoshots || {}; var why = { no_call: "no call", not_showing: "meeting window not showing", countdown: "notes are stopping", window_closed: "meeting window closed", hidden_not_updating: "meeting window not updating", locked: "screen locked", ambiguous: "several possible windows", no_window: "no meeting window" }; return "Auto screenshots" + (a.on ? (a.paused ? " \u00b7 Paused: " + (why[a.paused] || a.paused) + " \u00b7 " + a.count : " \u00b7 on \u00b7 " + a.count) : a.at_limit ? " \u00b7 limit reached (" + a.count + ")" : ""); }
                                color: Commons.Color.popups.text
                                font.pixelSize: metrics.body
                            }
                        }
                        UiText {
                            objectName: "stopNotice"
                            readonly property var stop: backend.recording ? backend.state.stopping : null
                            readonly property var idle: backend.recording ? backend.state.inactivity_chip : null
                            visible: !!stop || !!idle
                            width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap
                            text: stop ? "Notes stop in " + stop.in_s + " s \u00b7 press to keep" : idle ? "No sound for " + idle.minutes + " min \u00b7 press to stop notes" : ""
                            color: Commons.Color.popups.text; font.pixelSize: metrics.caption; font.bold: true
                            MouseArea {
                                anchors.fill: parent
                                cursorShape: Qt.PointingHandCursor
                                onClicked: { if (parent.stop) backend.send("record.keep", { gen: parent.stop.gen }); else backend.send("record.stop", { reason: "inactivity_chip" }); }
                            }
                        }
                        UiText {
                            objectName: "windowIdentity"
                            visible: backend.recording
                            width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap
                            readonly property var w: backend.state.call_window || {}
                            text: w.state === "bound" ? "Meeting window" + (w.class ? " \u00b7 " + w.class : "") : w.state === "ambiguous" ? "Several possible windows" : "No meeting window"
                            color: Commons.Color.popups.text; opacity: metrics.dim; font.pixelSize: metrics.caption
                        }
                        UiText { objectName: "autoShotsNotice"; visible: text !== ""; width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: root.autoShotsNotice; color: Commons.Color.popups.text; font.pixelSize: metrics.caption }
                        UiText { objectName: "meetingLanguageHint"; visible: text !== ""; width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: String(backend.state.language_hint || ""); color: Commons.Color.popups.text; opacity: metrics.dim; font.pixelSize: metrics.caption }
                    }

                    Column {   // ASK NEXT: up to 3 rows, each with a [1]/[2]/[3] badge
                        id: sugg
                        anchors.bottom: langBox.top
                        anchors.bottomMargin: Style.spacing.md
                        width: parent.width
                        UiText {
                            visible: backend.suggestions.length > 0
                            textFormat: Text.PlainText
                            text: "Ask next"
                            color: Commons.Color.popups.text
                            font.pixelSize: metrics.caption
                            font.bold: true
                            bottomPadding: Style.spacing.xs
                        }
                        Repeater {
                            model: backend.suggestions
                            Rectangle {
                                id: srow
                                required property string modelData
                                required property int index
                                objectName: "suggestion"
                                activeFocusOnTab: true
                                Accessible.role: Accessible.Button
                                Accessible.name: srow.modelData
                                Accessible.onPressAction: root.pickSuggestion(srow.index + 1)
                                Keys.onReturnPressed: root.pickSuggestion(srow.index + 1)
                                Keys.onEnterPressed: root.pickSuggestion(srow.index + 1)
                                Keys.onSpacePressed: root.pickSuggestion(srow.index + 1)
                                border.width: srow.activeFocus ? Style.normalBorderWidth : 0
                                border.color: Commons.Color.accent
                                width: sugg.width
                                height: Math.max(metrics.ctl, stext.implicitHeight + metrics.padY * 2)
                                radius: metrics.radius
                                color: sma.containsMouse || srow.activeFocus ? Style.controlFill(false, true, Commons.Color.foreground, Commons.Color.accent) : "transparent"
                                Rectangle {
                                    id: badge
                                    x: Style.spacing.md; anchors.verticalCenter: parent.verticalCenter
                                    width: Math.round(Style.space(20) * root.ts); height: width; radius: width / 2
                                    color: "transparent"   // monochrome badge: outline + number, no fill
                                    border.width: Style.normalBorderWidth
                                    border.color: Commons.Color.popups.text
                                    UiText {
                                        anchors.centerIn: parent
                                        textFormat: Text.PlainText
                                        text: String(srow.index + 1)
                                        color: Commons.Color.popups.text
                                        font.pixelSize: metrics.body
                                        font.bold: true
                                    }
                                }
                                UiText {
                                    id: stext
                                    anchors.left: badge.right; anchors.leftMargin: Style.spacing.lg
                                    anchors.right: parent.right; anchors.rightMargin: Style.spacing.md
                                    anchors.verticalCenter: parent.verticalCenter
                                    textFormat: Text.PlainText
                                    wrapMode: Text.Wrap
                                    maximumLineCount: 2
                                    elide: Text.ElideRight
                                    mayCut: true
                                    text: srow.modelData
                                    color: Commons.Color.popups.text
                                    font.pixelSize: metrics.subtitle
                                }
                                MouseArea { id: sma; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: root.pickSuggestion(srow.index + 1) }
                            }
                        }
                    }

                    // NOW: who asked, the question, status, and the answer larger than the transcript.
                    readonly property real below: composer.height + langBox.height + Style.spacing.xs + sugg.height + Style.spacing.md * 2
                    readonly property real avail: height - below - transcript.barHeight
                    NowCard {
                        id: nowPanel
                        daemon: backend
                        theme: metrics
                        status: root.status
                        themedLinks: root.themedLinks
                        open: root.nowOpen
                        onToggled: root.nowOpen = !root.nowOpen
                        // Team mode: only for a typed question, above the items.
                        visible: !root.team || (backend.now.turn >= 0 && !backend.now.automatic)
                        anchors.bottom: sugg.top
                        anchors.bottomMargin: root.tEmpty ? Style.spacing.md + convo.avail - height : Style.spacing.md   // nothing to list: rise to the hint line
                        width: parent.width
                        height: !root.nowOpen ? nowWant : root.panel ? Math.min(nowWant, convo.avail * 0.35) : root.tEmpty ? Math.min(nowWant, convo.avail) : root.tList ? Math.min(nowWant, convo.avail * 0.7) : convo.avail
                    }

                    // Team meeting: replaces NOW. Last time drawer, "Earlier task?" callout, items by kind.
                    ItemsPanel {
                        id: itemsPanel
                        objectName: "itemsPanel"
                        daemon: backend
                        theme: metrics
                        iv: root.iv
                        lastOpen: root.lastOpen
                        lastTime: root.lastTime
                        brief: root.briefOpen ? root.brief : null
                        kindFilter: root.itemsFilter
                        onBriefClosed: root.closeBrief()
                        onClearFilter: { root.itemsFilter = ""; root.itemsOpen = false; }
                        onLastOpenToggled: root.lastOpen = !root.lastOpen
                        onItemsChanged: root.loadLastTime()
                        onPrepareRequested: root.showLibrary("candidate")
                        visible: root.panel
                        anchors.bottom: nowPanel.visible ? nowPanel.top : sugg.top
                        anchors.bottomMargin: Style.spacing.md
                        width: parent.width
                        height: root.tList ? Math.min(want, convo.avail * (nowPanel.visible ? 0.4 : 0.7)) : Math.max(0, convo.avail - (nowPanel.visible ? nowPanel.height + Style.spacing.md : 0))
                    }

                    Transcript {
                        id: transcript
                        daemon: backend
                        theme: metrics
                        themedLinks: root.themedLinks
                        open: root.transcriptOpen
                        onToggled: root.transcriptOpen = !root.transcriptOpen
                        anchors.top: parent.top
                        width: parent.width
                        height: root.tEmpty ? barHeight : (root.panel ? itemsPanel : nowPanel).y
                    }
                }
            }

            Component {   // top of the Library's Settings tab: captioned cells, one control tall each
                id: settingsControls
                Column {   // the cells, then why a model list is empty
                    id: scol
                    width: parent ? parent.width : 0
                Flow {
                    id: sflow
                    readonly property real cellW: Math.round(Style.space(240) * metrics.ts)
                    width: scol.width
                    spacing: metrics.gap
                    bottomPadding: metrics.gap
                    Cell {
                        theme: metrics; width: sflow.cellW; label: backend.lockedLabel("chat_provider", "Chat provider")
                        Select {
                            objectName: "chatProvider"
                            accessibleName: "Chat provider"
                            theme: metrics; anchors.fill: parent
                            enabled: !backend.isLocked("chat_provider")
                            value: String(backend.settings.chat_provider || "")
                            options: root.providers.filter(function(p) { return p.kind !== "speech"; }).map(function(p) { return { value: p.id, label: p.name || p.id }; })
                            onChanged: function(v) { root.setProvider(false, v); }
                        }
                    }
                    Cell {
                        theme: metrics; width: sflow.cellW; label: backend.lockedLabel("chat_model", "Chat model")
                        Select {   // typing filters the list
                            objectName: "chatModel"
                            accessibleName: "Chat model"
                            searchable: true
                            theme: metrics; anchors.fill: parent
                            enabled: !backend.isLocked("chat_model")
                            value: String(backend.settings.chat_model || "")
                            options: root.models.map(function(m) { return String(m); })
                            triggerLabel: "default"
                            onChanged: function(v) { backend.setSetting("chat_model", v); }
                        }
                    }
                    Cell {
                        theme: metrics; width: sflow.cellW; label: "Other model id"
                        Input {   // a model id the list does not have
                            objectName: "customModel"
                            accessibleName: "Other model id"
                            ts: metrics.ts
                            anchors.fill: parent
                            placeholderText: "or type a model id"
                            onAccepted: { if (text.trim() !== "") backend.setSetting("chat_model", text.trim()); text = ""; }
                        }
                    }
                    Cell {   // automatic answers while a call is recorded
                        theme: metrics; width: sflow.cellW; label: backend.lockedLabel("live_provider", "Live answers provider")
                        Select {
                            objectName: "liveProvider"
                            accessibleName: "Live answers provider"
                            theme: metrics; anchors.fill: parent
                            enabled: !backend.isLocked("live_provider")
                            value: String(backend.settings.live_provider || "")
                            options: root.providers.filter(function(p) { return p.kind !== "speech"; }).map(function(p) { return { value: p.id, label: p.name || p.id }; })
                            onChanged: function(v) { root.setProvider(true, v); }
                        }
                    }
                    Cell {
                        theme: metrics; width: sflow.cellW; label: backend.lockedLabel("live_model", "Live answers model")
                        Select {
                            objectName: "liveModel"
                            accessibleName: "Live answers model"
                            searchable: true
                            theme: metrics; anchors.fill: parent
                            enabled: !backend.isLocked("live_model")
                            value: String(backend.settings.live_model || "")
                            options: root.liveModels.map(function(m) { return String(m); })
                            triggerLabel: "default"
                            onChanged: function(v) { backend.setSetting("live_model", v); }
                        }
                    }
                    Cell {
                        theme: metrics; width: sflow.cellW; label: backend.lockedLabel("response_pace", "Pace")
                        Select {
                            objectName: "pace"
                            accessibleName: "Pace"
                            theme: metrics; anchors.fill: parent
                            enabled: !backend.isLocked("response_pace")
                            value: String(backend.settings.response_pace || "Balanced")
                            options: root.paces
                            onChanged: function(v) { backend.setSetting("response_pace", v); }
                        }
                    }
                    Cell {
                        theme: metrics; width: sflow.cellW; label: "No context"
                        RowLayout {
                            anchors.fill: parent
                            Check { objectName: "noContext"; ts: metrics.ts; accessibleName: "No context"; Layout.alignment: Qt.AlignVCenter; checked: root.noContext; onToggled: root.noContext = !root.noContext }
                        }
                    }
                    Cell {   // stop notes after N minutes with no sound, 0 = off
                        theme: metrics; width: sflow.cellW
                        label: backend.lockedLabel("inactivity_stop_minutes", Number(backend.settings.inactivity_stop_minutes) === 0 ? "Stop on silence: off" : "Stop after " + (backend.settings.inactivity_stop_minutes === undefined ? 10 : backend.settings.inactivity_stop_minutes) + " min of silence")
                        PanelSlider {
                            objectName: "inactivityMinutes"
                            Accessible.role: Accessible.Slider; Accessible.name: "Stop after minutes of silence"; property string accName: "Stop after minutes of silence"
                            anchors.verticalCenter: parent.verticalCenter
                            width: parent.width
                            enabled: !backend.isLocked("inactivity_stop_minutes")
                            minimum: 0; maximum: 240; step: 5; integer: true
                            trackHeight: Math.max(4, Math.round(Style.spacing.controlHeight * 0.11 * metrics.ts))
                            knobSize: Math.max(14, Math.round(Style.spacing.controlHeight * 0.38 * metrics.ts))
                            value: backend.settings.inactivity_stop_minutes === undefined ? 10 : Number(backend.settings.inactivity_stop_minutes)
                            trackColor: Qt.alpha(Commons.Color.popups.text, 0.2)
                            fillColor: Commons.Color.popups.text
                            knobColor: Commons.Color.popups.text
                            onMoved: function(v) { var n = Math.round(v / 5) * 5; if (n !== Number(backend.settings.inactivity_stop_minutes)) backend.setSetting("inactivity_stop_minutes", n); }
                        }
                    }
                    Cell {   // overlay text size, 80..160 % (Ctrl+= / Ctrl+- / Ctrl+0)
                        theme: metrics; width: sflow.cellW; label: backend.lockedLabel("text_scale", "Text size " + Math.round(backend.textScale * 100) + "%")
                        PanelSlider {
                            objectName: "textSize"
                            Accessible.role: Accessible.Slider; Accessible.name: "Text size"; property string accName: "Text size"
                            anchors.verticalCenter: parent.verticalCenter
                            width: parent.width
                            enabled: !backend.isLocked("text_scale")
                            minimum: 80; maximum: 160; step: 10; integer: true
                            trackHeight: Math.max(4, Math.round(Style.spacing.controlHeight * 0.11 * metrics.ts))
                            knobSize: Math.max(14, Math.round(Style.spacing.controlHeight * 0.38 * metrics.ts))
                            value: Math.round(backend.textScale * 100)
                            trackColor: Qt.alpha(Commons.Color.popups.text, 0.2)
                            fillColor: Commons.Color.popups.text
                            knobColor: Commons.Color.popups.text
                            onMoved: function(v) { var n = Math.round(v / 10) * 10; if (n !== Math.round(backend.textScale * 100)) backend.setSetting("text_scale", n); }
                        }
                    }
                }
                UiText { visible: root.modelsError !== ""; width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: "Error: could not list chat models. " + root.modelsError + root.fix(root.chatProvider); color: Commons.Color.popups.text; font.pixelSize: metrics.caption }
                UiText { visible: root.liveModelsError !== ""; width: parent.width; textFormat: Text.PlainText; wrapMode: Text.Wrap; text: "Error: could not list live answer models. " + root.liveModelsError + root.fix(root.liveProvider); color: Commons.Color.popups.text; font.pixelSize: metrics.caption }
                Flow {
                    width: parent.width
                    spacing: metrics.gap
                    bottomPadding: metrics.gap
                    IconButton { objectName: "showLivePrompt"; ts: metrics.ts; text: "Show live prompt"; bordered: true; tooltipText: "Preview the full live answer prompt"; onClicked: root.openPromptPreview("live", null) }
                    IconButton { objectName: "showRecapPrompt"; ts: metrics.ts; text: "Show recap prompt"; bordered: true; tooltipText: "Preview the full recap prompt"; onClicked: root.openPromptPreview("recap", null) }
                }
                Column {
                    width: parent.width
                    spacing: Style.spacing.xs
                    bottomPadding: metrics.gap
                    UiText {
                        objectName: "voiceStatus"
                        width: parent.width
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        text: backend.voiceEnrolling ? "Owner voice: recording (12 s)\u2026" : backend.voice.enrolled ? (root.voicePaused ? "Owner voice: enrolled (check paused)" : "Owner voice: enrolled") : "Owner voice: not enrolled"
                        color: Commons.Color.popups.text
                        font.pixelSize: metrics.body
                        font.bold: true
                    }
                    UiText {
                        objectName: "voiceSentence"
                        visible: backend.voiceEnrolling || !backend.voice.enrolled
                        width: parent.width
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        text: "The quick brown fox jumps over the lazy dog while I read this sentence at my usual pace. In our next meeting we will review the plan, agree on the dates and write down who does what."
                        color: Commons.Color.popups.text
                        opacity: metrics.dim
                        font.italic: true
                        font.pixelSize: metrics.caption
                    }
                    UiText {
                        objectName: "voiceError"
                        visible: backend.voiceError !== ""
                        width: parent.width
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        text: "Error: " + backend.voiceError
                        color: Commons.Color.popups.text
                        font.pixelSize: metrics.caption
                    }
                    RowLayout {
                        width: parent.width
                        height: metrics.ctl
                        spacing: metrics.gap
                        IconButton {
                            objectName: "voiceRecord"
                            ts: metrics.ts
                            Layout.alignment: Qt.AlignVCenter
                            visible: !backend.voice.enrolled
                            enabled: !backend.voiceEnrolling && !backend.recording
                            opacity: enabled ? 1 : 0.5
                            text: "Record my voice"
                            onClicked: backend.enrollVoice()
                        }
                        IconButton {
                            objectName: "voiceRecordAgain"
                            ts: metrics.ts
                            Layout.alignment: Qt.AlignVCenter
                            visible: backend.voice.enrolled === true
                            enabled: !backend.voiceEnrolling && !backend.recording
                            opacity: enabled ? 1 : 0.5
                            text: "Record again"
                            onClicked: backend.enrollVoice()
                        }
                        IconButton {
                            objectName: "voiceDelete"
                            ts: metrics.ts
                            Layout.alignment: Qt.AlignVCenter
                            visible: backend.voice.enrolled === true
                            enabled: !backend.voiceEnrolling
                            opacity: enabled ? 1 : 0.5
                            text: "Delete"
                            onClicked: backend.deleteVoice()
                        }
                        UiText {
                            Layout.alignment: Qt.AlignVCenter
                            textFormat: Text.PlainText
                            text: backend.lockedLabel("voice_check_paused", "Pause check")
                            color: Commons.Color.popups.text
                            font.pixelSize: metrics.body
                        }
                        Check {
                            objectName: "voicePause"
                            ts: metrics.ts
                            accessibleName: "Pause check"
                            Layout.alignment: Qt.AlignVCenter
                            enabled: !backend.isLocked("voice_check_paused")
                            checked: root.voicePaused
                            onToggled: backend.setVoicePaused(!root.voicePaused)
                        }
                        Item { Layout.fillWidth: true }
                    }
                    RowLayout {
                        width: parent.width
                        height: metrics.ctl
                        spacing: metrics.gap
                        UiText {
                            Layout.alignment: Qt.AlignVCenter
                            textFormat: Text.PlainText
                            text: backend.lockedLabel("voice_commands", "Voice commands")
                            color: Commons.Color.popups.text
                            font.pixelSize: metrics.body
                        }
                        Check {
                            objectName: "voiceCommandsToggle"
                            ts: metrics.ts
                            accessibleName: "Voice commands"
                            Layout.alignment: Qt.AlignVCenter
                            enabled: !backend.isLocked("voice_commands") && backend.voice.enrolled === true && !root.voicePaused
                            checked: backend.settings.voice_commands === true
                            onToggled: {
                                var next = backend.settings.voice_commands !== true;
                                backend.setSetting("voice_commands", next, function(r) {
                                    root.voiceCmdError = r.ok ? "" : String(r.error || "Could not update voice commands.");
                                });
                            }
                        }
                        UiText {
                            Layout.alignment: Qt.AlignVCenter
                            textFormat: Text.PlainText
                            text: backend.lockedLabel("voice_command_phrase", "Phrase")
                            color: Commons.Color.popups.text
                            font.pixelSize: metrics.body
                        }
                        Input {
                            id: voicePhraseInput
                            objectName: "voiceCommandPhrase"
                            accessibleName: "Voice command phrase"
                            ts: metrics.ts
                            Layout.fillWidth: true
                            Layout.alignment: Qt.AlignVCenter
                            enabled: !backend.isLocked("voice_command_phrase")
                            text: String(backend.settings.voice_command_phrase !== undefined ? backend.settings.voice_command_phrase : "hey meeting")
                            placeholderText: "hey meeting"
                            onEditingFinished: {
                                var cur = String(backend.settings.voice_command_phrase !== undefined ? backend.settings.voice_command_phrase : "hey meeting");
                                if (text !== cur) backend.setSetting("voice_command_phrase", text);
                            }
                        }
                    }
                    UiText {
                        objectName: "voiceCommandReason"
                        visible: text !== ""
                        width: parent.width
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        text: {
                            var reason = !backend.voice.enrolled ? "Enroll your voice before turning on voice commands." : (root.voicePaused ? "Resume the voice check before turning on voice commands." : root.voiceCmdError);
                            return (reason !== "" ? reason + " " : "") + "Commands need about 1.5 seconds of clear speech. In testing, about 1 in 20 commands from the enrolled speaker were missed.";
                        }
                        color: Commons.Color.popups.text
                        opacity: metrics.dim
                        font.pixelSize: metrics.caption
                    }
                }
                }
            }

            // Scrollable preview of a chip or a sent reference.
            Rectangle {
                visible: root.previewText !== "" && !root.compact   // kept for the full view
                anchors.fill: parent
                anchors.margins: Style.space(40)
                color: root.solid
                border.color: Commons.Color.popups.border
                border.width: Style.normalBorderWidth
                radius: metrics.radius
                ScrollView {
                    anchors.fill: parent
                    anchors.margins: Style.spacing.md
                    UiText {
                        width: card.width - Style.space(120)
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        text: root.previewText
                        color: Commons.Color.popups.text
                        font.pixelSize: metrics.body
                    }
                }
                IconButton { ts: root.ts; anchors.top: parent.top; anchors.right: parent.right; text: "Close"; tooltipText: "Close the preview"; onClicked: root.previewText = "" }
            }

            // Read-only scrollable prompt preview dialog (recipes and AI settings).
            Rectangle {
                objectName: "promptPreviewDialog"
                visible: root.promptPreviewOpen && !root.compact
                anchors.fill: parent
                anchors.topMargin: Style.space(84)
                anchors.leftMargin: Style.space(40)
                anchors.rightMargin: Style.space(40)
                anchors.bottomMargin: Style.space(40)
                color: root.solid
                border.color: Commons.Color.popups.border
                border.width: Style.normalBorderWidth
                radius: metrics.radius
                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: Style.spacing.md
                    spacing: Style.spacing.sm
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: metrics.gap
                        UiText {
                            objectName: "promptPreviewTitle"
                            Layout.fillWidth: true
                            Layout.alignment: Qt.AlignVCenter
                            textFormat: Text.PlainText
                            text: root.promptPreviewTitle
                            color: Commons.Color.popups.text
                            font.pixelSize: metrics.subtitle
                            font.bold: true
                        }
                        IconButton { objectName: "promptPreviewClose"; ts: metrics.ts; Layout.alignment: Qt.AlignVCenter; text: "Close"; tooltipText: "Close prompt preview"; onClicked: root.promptPreviewOpen = false }
                    }
                    ScrollView {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        contentWidth: availableWidth
                        UiText {
                            objectName: "promptPreviewText"
                            width: card.width - Style.space(120)
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            text: root.promptPreviewLoading ? "Loading…" : root.promptPreviewError !== "" ? ("Error: " + root.promptPreviewError) : ("SYSTEM:\n" + root.promptPreviewSystem + "\n\nUSER:\n" + root.promptPreviewUser)
                            color: Commons.Color.popups.text
                            font.pixelSize: metrics.body
                        }
                    }
                }
            }

            // Resize zones on the edges (6 px) and corners (12 px).
            component Grip: MouseArea {
                property string edges: ""
                onPressed: function(m) { var g = mapToItem(null, m.x, m.y); root.beginGrab(g.x, g.y); }
                onPositionChanged: function(m) { if (pressed) { const g = mapToItem(null, m.x, m.y); root.dragTo(edges, g.x, g.y); } }
                onReleased: root.endGrab()
            }
            Grip { edges: "l"; cursorShape: Qt.SizeHorCursor; x: 0; y: 12; width: 6; height: parent.height - 24 }
            Grip { edges: "r"; cursorShape: Qt.SizeHorCursor; x: parent.width - 6; y: 12; width: 6; height: parent.height - 24 }
            Grip { edges: "t"; cursorShape: Qt.SizeVerCursor; x: 12; y: 0; width: parent.width - 24; height: 6 }
            Grip { edges: "b"; cursorShape: Qt.SizeVerCursor; x: 12; y: parent.height - 6; width: parent.width - 24; height: 6 }
            Grip { edges: "tl"; cursorShape: Qt.SizeFDiagCursor; x: 0; y: 0; width: 12; height: 12 }
            Grip { edges: "br"; cursorShape: Qt.SizeFDiagCursor; x: parent.width - 12; y: parent.height - 12; width: 12; height: 12 }
            Grip { edges: "tr"; cursorShape: Qt.SizeBDiagCursor; x: parent.width - 12; y: 0; width: 12; height: 12 }
            Grip { edges: "bl"; cursorShape: Qt.SizeBDiagCursor; x: 0; y: parent.height - 12; width: 12; height: 12 }

            Confirm { id: confirm; theme: metrics; anchors.fill: parent; visible: confirm.opened && !root.compact }   // a pending question waits for the full view
        }
    }
}
