#!/usr/bin/env python3
"""Stand-in for the nixarchy-meetingai daemon (stdlib only).

usage: fake-daemon.py SOCKET_PATH LOG_PATH [--auto] [--live] [--live-since=MS_AGO] [--k8s] [--team] [--team-minor] [--interviewer] [--first-run] [--error] [--drop] [--stale] [--reask] [--call] [--providers] [--locked] [--export-ask] [--library] [--lines] [--bar] [--scale=PERCENT] [--size=WxH]

--k8s is --live with one scene: Priya asks "Explain k8s and how it is working?", a real claude-sub haiku
answer (fixtures/k8s-live-answer.md if present, else k8s-answer.md) streams in, then its real suggestions. --scale sets the text_scale setting.

--team is a team meeting in a series: items (with drafts), one earlier_item event, last_time. It runs on --live's paced stream.

--interviewer is the interviewer-mode protocol: a candidate with documents and 8 questions in mixed statuses,
record.start refused with consent_required until it carries consent:true, then a transcript and one probe (automatic answer).

--providers: the real provider list, providers.status and a models.list per provider (replies carry `provider`; claude-sub answers a second late,
out of order, and opencode fails), for the SCENARIO=providers switch in live-shots.sh.

--bar (#126) is the bar menu, chips and key commands, idle at first: record.pause {on} toggles paused / paused_ms / paused_at, chat.catch_up,
chat.ask_recent and bookmark.now answer, and the test.* commands set mic/system/cloud (test.bar), emit answer.done (test.answer_done) and make
the three key commands fail with the daemon's texts (test.fail). Requests are logged as "payload <cmd> <json>".

--call writes a running Zoom call ("Weekly sync", pid of this process) to ../meeting-mode.json beside the socket's directory and
stays idle (not recording), so the bar shows the outlined dot and the "Take notes?" chip. record.start is logged with its title.

--drop cuts the first connection mid-answer. Like the real daemon, the answer goes on for whoever is connected, and a client that
(re)connects gets nothing replayed: it must ask transcript.get and now.get for what it missed.

--live plays a paced meeting instead: recording on, words arriving as
partials, a question from the other side, a streamed answer (with a link), 3 suggestions, levels events, and a
typed question (answer.started with a question and automatic=false). chat.send in any mode answers the same way.

Speaks the newline-delimited JSON protocol: replies to every request with
{"id","ok":true,"data":...}, appends each received cmd to LOG_PATH, and
streams a fake transcript and answer to each client once it asks state.get.
"""
import itertools
import json
import math
import os
import socket
import socketserver
import sys
import threading
import time

sock_path, log_path = sys.argv[1], sys.argv[2]
auto = "--auto" in sys.argv
k8s = "--k8s" in sys.argv
team_minor = "--team-minor" in sys.argv   # --team with every action minor: the Actions group holds only "Mentioned (n)"
team = "--team" in sys.argv or team_minor
iv = "--interviewer" in sys.argv
dropped = [False]
first_run = "--first-run" in sys.argv   # no provider, speech not ready: the Setup card
err = "--error" in sys.argv          # a typed question starts, waits, then fails (Writing bar, then Retry)
stale = "--stale" in sys.argv        # turn 2 starts, then the late tail of turn 1 arrives: the client must drop it
reask = "--reask" in sys.argv        # connect while turn 1 streams (now.get says writing), then ask: turn 1's late delta must not take the new question
drop = "--drop" in sys.argv          # the first connection is cut mid-answer; the client reconnects and asks transcript.get / now.get
providers = "--providers" in sys.argv
call = "--call" in sys.argv
slow = "--slow-settings" in sys.argv   # settings.get answers after 2.5 s and no settings event is pushed: the client must wait for them
locked = "--locked" in sys.argv       # settings fixed by Nix: chat_provider, meeting_mode, text_scale
voice_mode = "--voice" in sys.argv     # transcript.get room row, transcript.relabel, direct room final, and voice.* commands
grounded = "--grounded" in sys.argv   # citations, search, old-window jump, rename, and stale suggestion
NEXT_TURN = threading.Event()
bar = "--bar" in sys.argv             # the bar widget and the key commands (#126)
BAR_FAIL = [False]
lines_mode = "--lines" in sys.argv    # line actions (correct, bookmark, ask), meeting view, regenerate, and saved sources
export_ask = "--export-ask" in sys.argv   # emit export.folder_needed after connect
delete_export = "--delete-export" in sys.argv
series_suggest = "--series-suggest" in sys.argv   # series.suggest offers: make (meeting 1, reply delayed 0.6 s) and join (meeting 3)
discard = "--discard" in sys.argv   # meeting.discardable events (ids 10, 99, 98, 97), notes.get discardable for 3, 10 and 99, and session.discard answers
library = "--library" in sys.argv or series_suggest or discard     # a second meeting, per-meeting notes answered after 0.8 s, and notes.bump
compact_arg = "--compact" in sys.argv   # #138: start in the compact view, with the live fixture
desktop = "--desktop" in sys.argv   # copy buttons, notes-ready casts and recording toggles driven by the harness's test.* commands
DESK = {"refuse_summary": False, "brief": "series"}   # brief: which brief.get reply (#130)
LIB_NOTES = {"1": "# Meeting recap\n## Summary\nfake", "3": "# Quick recap\nfake" if discard else ""}
LIB_ITEMS = [{"id": "f1", "meeting_id": 1, "series_id": None, "kind": "action", "text": "File the release notes", "owner": None, "due": None, "status": "open",
              "source_line": None, "t0": None, "origin_item": None, "draft": 0, "minor": False, "filed": "https://example.test/issues/42", "created_at": "2026-10-30 09:30:00"}]   # an agent filed it (#133)
stopping_arg = next((a.split("=", 1)[1] if "=" in a else "call_end:7:30" for a in sys.argv if a == "--stopping" or a.startswith("--stopping=")), None)
inactivity_arg = next((int(a.split("=", 1)[1]) if "=" in a else 10 for a in sys.argv if a == "--inactivity" or a.startswith("--inactivity=")), None)
window_states = "--window-states" in sys.argv
voice_command_sc = "--voice-command" in sys.argv
watch_alert_sc = "--watch-alert" in sys.argv
speakers_sc = "--speakers" in sys.argv
show_prompt_sc = "--show-prompt" in sys.argv
fallback_toast_sc = "--fallback-toast" in sys.argv
call_win_arg = next((a.split("=", 1)[1] for a in sys.argv if a.startswith("--call-window=")), "bound:Zoom" if window_states or stopping_arg else "")
paused_arg = next((a.split("=", 1)[1] for a in sys.argv if a.startswith("--autoshots-paused=")), "countdown" if stopping_arg else None)
for_call = "--for-call" in sys.argv or bool(stopping_arg)
live = "--live" in sys.argv or compact_arg or k8s or team or iv or err or drop or bool(stopping_arg) or inactivity_arg is not None or window_states or voice_command_sc or watch_alert_sc or speakers_sc or show_prompt_sc or fallback_toast_sc
scale = next((int(a.split("=")[1]) for a in sys.argv if a.startswith("--scale=")), 100)
FIXTURES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures")
live_ago = next((int(a.split("=")[1]) for a in sys.argv if a.startswith("--live-since=")), 754_000)   # --live-since=<ms-ago>: where the recording started
AUTO = [0]
DELETES = [0]
PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC"   # 1x1
SHOTS = [{"id": 7, "meeting": "1", "time": 65.0, "mime": "image/png", "automatic": True}, {"id": 8, "meeting": "1", "time": 130.0, "mime": "image/png", "automatic": False}]
def _parse_stopping(spec):
    if not spec:
        return None
    parts = spec.split(":")
    return {"reason": parts[0] or "call_end", "gen": int(parts[1]) if len(parts) > 1 else 7, "in_s": int(parts[2]) if len(parts) > 2 else 30}
def _parse_window(spec):
    if not spec:
        return {"state": "none", "class": ""}
    parts = spec.split(":", 1)
    return {"state": parts[0], "class": parts[1] if len(parts) > 1 else ""}
state = {"recording": live, "since": int(time.time() * 1000) - live_ago if live else 0, "mic": True, "system": True}
if live:
    state["meeting"] = "m-live"
state.update(handoff=None, handoff_pending=False, for_call=for_call, stopping=_parse_stopping(stopping_arg), inactivity_chip={"minutes": inactivity_arg} if inactivity_arg is not None else None,
             call_window=_parse_window(call_win_arg),
             autoshots={"on": bool(paused_arg), "count": 4 if paused_arg else 0, "at_limit": False, "paused": paused_arg},
             meeting_language=None, meeting_language_label="English", language_hint="Parakeet detects the language itself. This sets the language of answers and notes, over the answer language setting. Norwegian needs Deepgram.",
             languages=[{"code": c, "name": n} for c, n in (("en", "English"), ("pl", "Polish"), ("de", "German"), ("fr", "French"), ("es", "Spanish"))])   # Parakeet's, no Norwegian
if bar:
    state.update(paused=False, paused_ms=0, paused_at=0, cloud=False)
FINISH = [0.0]      # test.new_call: the old meeting is saved until this time; record.start is refused before it
HANDOFFS = [0]
MEETINGS = itertools.count(1)   # record.start names the new meeting m-<n>
if first_run:
    state.update(ready={"chat": False, "speech": False}, hints={"chat": "No AI provider is set up. Open Providers to add a key, or use a subscription CLI or Ollama.", "speech": "Speech-to-text is not ready. Check the Parakeet model, or add a Deepgram key in Providers."})
MODELS = {   # models.list per provider; a string is the daemon's error
    "claude-sub": ["sonnet", "opus", "haiku"],
    "agy-sub": ["gemini-3.8-flash-low", "gemini-3.8-pro"],
    "opencode": "OpenCode is not signed in. Run `opencode auth login`.",
    "codex-sub": ["default", "gpt-5.2-codex", "gpt-5.2"],
    "ollama-cloud": ["gpt-oss:120b", "qwen3-coder:480b"],
    "ollama": ["qwen3.8:27b", "llama4:8b"],
}
SPOKEN = []   # the final transcript lines so far, for transcript.get
ANSWER = {"question": "", "body": "", "streaming": False, "suggestions": []}   # the answer in flight, for now.get
NOTICED = []
TURNS = itertools.count(2)
HANDLERS = set()   # connected clients: --drop's answer goes to whoever is connected, as the real daemon's does
VOICE = {"enrolled": False, "model": "", "created": 0}
settings = {"auto_record_on_call": auto, "inactivity_stop_minutes": 10, "reduce_motion": False, "chat_provider": "claude-sub", "chat_model": "sonnet", "live_provider": "claude-sub", "live_model": "haiku", "response_pace": "Balanced", "text_scale": scale, "voice_check_paused": False, "voice_commands": False, "voice_command_phrase": "hey meeting", "export_meetings": True, "export_folder": ""}


if voice_mode:
    state["meeting"] = "m1"
if grounded or lines_mode:
    state["meeting"] = "m1"

GROUND_ROWS = [
    {"line": 1, "id": "old-1", "meeting": "m1", "who": "system", "speaker": "Speaker 2", "speaker_key": "1", "text": "Old migration detail", "t0": 61.0, "t1": 64.0},
    {"line": 2, "id": "line-2", "meeting": "m1", "who": "system", "speaker": "Speaker 2", "speaker_key": "1", "text": "Current launch plan", "t0": 724.0, "t1": 728.0},
    {"line": 3, "id": "line-3", "meeting": "m1", "who": "mic", "speaker": "", "speaker_key": "", "text": "Ship on Friday", "t0": 730.0, "t1": 733.0},
    {"line": 1, "id": "other-1", "meeting": "m2", "who": "system", "speaker": "Dana", "speaker_key": "0", "text": "Other migration detail", "t0": 90.0, "t1": 94.0},
]
GROUND_SOURCES = [
    {"kind": "line", "id": "line-2", "t0": 724.0, "t1": 728.0, "speaker": "Speaker 2", "snippet": "Current launch plan"},
    {"kind": "notes", "id": "old-1", "t0": 600.0, "t1": 912.0, "speaker": "", "snippet": "Earlier migration notes"},
]
RENAMED = [False]
ASK = {"error": False, "slow": False, "series": False}   # meetings.ask in grounded mode (#132)
TYPED = []            # typed notes (#128): {"id", "meeting", "t", "text"}
TYPED_STALE = set()   # meetings whose typed notes changed: notes.get says stale
TYPED_IDS = [0]       # monotonic, like the AUTOINCREMENT table
SHIPPED_RECIPES = [{"id": 1, "name": "Follow-up email", "prompt": "Draft a follow-up email.", "builtin": "follow_up_email"},
                   {"id": 2, "name": "Status update", "prompt": "Write a status update.", "builtin": "status_update"}]
RECIPES = [dict(r) for r in SHIPPED_RECIPES]   # recipes (#129), in list order
RECIPE_IDS = [2]
GROUND_NOW = {"status": "idle", "question": "", "answer": "", "turn": 0, "cite_max": 0, "cite_notes": 0, "sources": [], "suggestions": []}
LINE_ROWS = [
    {"line": 1, "id": "line-1", "meeting": "m1", "who": "system", "speaker": "Sam", "speaker_key": "0", "text": "Misheard Kafka lag", "t0": 65.0, "t1": 69.0, "edited": False, "bookmarked": False},
    {"line": 2, "id": "line-2", "meeting": "m1", "who": "mic", "speaker": "", "speaker_key": "", "text": "We will pad the migration by two days", "t0": 125.0, "t1": 129.0, "edited": False, "bookmarked": False},
    {"line": 1, "id": "past-chunk", "meeting": "1", "who": "system", "speaker": "Alex", "speaker_key": "0", "text": "Past chunk moment", "t0": 60.0, "t1": 64.0, "edited": False, "bookmarked": False},
    {"line": 2, "id": "past-item", "meeting": "1", "who": "mic", "speaker": "", "speaker_key": "", "text": "Past item moment", "t0": 125.0, "t1": 129.0, "edited": False, "bookmarked": False},
    {"line": 3, "id": "past-bmark", "meeting": "1", "who": "system", "speaker": "Alex", "speaker_key": "0", "text": "Past bookmark moment", "t0": 240.0, "t1": 244.0, "edited": False, "bookmarked": True},
]
LINE_NOTES = {
    "text": "## Summary\nInitial notes",
    "stale": False,
    "status": "ready",
    "chunks": [{"t0": 60.0, "t1": 180.0, "body": "Discussed the rollout window.", "line": "past-chunk"}],
}
LINE_ITEMS = [
    {"id": "li-1", "meeting_id": "1", "series_id": None, "kind": "action", "text": "Pad the migration by two days", "owner": "Sam", "due": "Tuesday", "status": "open", "source_line": 2, "t0": 125.0, "line": "past-item", "origin_item": None, "origin_text": None, "draft": 0, "created_at": "2026-10-30 09:02:00"},
    {"id": "li-2", "meeting_id": "1", "series_id": None, "kind": "decision", "text": "Keep single-region first", "owner": None, "due": None, "status": "open", "source_line": None, "t0": 180.0, "line": None, "origin_item": None, "origin_text": None, "draft": 0, "created_at": "2026-10-30 09:03:00"},
    {"id": "li-3", "meeting_id": "1", "series_id": None, "kind": "action", "text": "Look at the dashboard colours", "owner": None, "due": None, "status": "open", "source_line": None, "t0": None, "line": None, "origin_item": None, "origin_text": None, "draft": 0, "minor": True, "created_at": "2026-10-30 09:04:00"},
]
LINE_SAVED_SOURCES = [
    {"kind": "line", "id": "past-chunk", "t0": 60.0, "t1": 64.0, "speaker": "Alex", "snippet": "Past chunk moment"},
]


def voice_status():
    return {"enrolled": VOICE["enrolled"], "model": VOICE["model"], "created": VOICE["created"], "paused": bool(settings.get("voice_check_paused", False))}
DATA = {
    # The real daemon's providers (src/ai/catalog/providers.rs).
    "providers.list": [
        {"id": "claude-sub", "name": "Claude (subscription)", "requires_key": False, "has_key": False},
        {"id": "agy-sub", "name": "Antigravity (subscription)", "requires_key": False, "has_key": False},
        {"id": "opencode", "name": "OpenCode", "requires_key": False, "has_key": False},
        {"id": "codex-sub", "name": "ChatGPT / Codex (subscription)", "requires_key": False, "has_key": False},
        {"id": "ollama-cloud", "name": "Ollama Cloud", "requires_key": True, "has_key": False},
        {"id": "ollama", "name": "Ollama (local)", "requires_key": False, "has_key": False},
    ],
    "providers.status": [
        {"id": "claude-sub", "name": "Claude (subscription)", "state": "ready", "login": "claude", "cli": "claude"},
        {"id": "agy-sub", "name": "Antigravity (subscription)", "state": "not_logged_in", "login": "agy", "cli": "agy"},
        {"id": "opencode", "name": "OpenCode", "state": "not_logged_in", "login": "opencode auth login", "cli": "opencode"},
        {"id": "codex-sub", "name": "ChatGPT / Codex (subscription)", "state": "not_installed", "login": "codex login", "cli": "codex"},
        {"id": "ollama-cloud", "name": "Ollama Cloud", "state": "no_key", "login": "set OLLAMA_API_KEY in the service environment, or add the key here", "cli": None},
        {"id": "ollama", "name": "Ollama (local)", "state": "ready", "login": "ollama serve", "cli": None},
    ],
    "session.list": [{"id": 1, "kind": "meeting", "title": "Fake standup", "started_at": "2026-10-30 09:00:00", "duration_seconds": 2520, "line_count": 412},
                     {"id": 2, "kind": "chat", "title": "Fake chat", "updated_at": 1793400000000}],
    "settings.search": [
        {"key": "overlay_w", "label": "Overlay width", "value": -1},
        {"key": "auto_record_on_call", "label": "Take notes automatically when a call starts", "value": auto},
        {"key": "reduce_motion", "label": "Reduce motion", "value": False},
        {"key": "export_meetings", "label": "Export meetings", "value": True},
        {"key": "export_folder", "label": "Export folder", "value": ""},
        {"key": "keep_audio", "label": "Keep audio", "value": False},   # the Library's label override names it (#131)
        {"key": "audio_keep_hours", "label": "Audio keep hours", "value": 24},
        {"key": "parakeet_hotwords", "label": "Parakeet hotwords", "value": False},   # the Library's label override names it (#168)
        {"key": "mcp_allow_write", "label": "Mcp allow write", "value": False},   # the Library's label override names it (#133)
        {"key": "capture_exclude_apps", "label": "Capture exclude apps", "value": "Nixi"},   # #141, named by the override too
        {"key": "gmail_drafts", "label": "Gmail drafts", "value": True},   # on, with gog not ready: the hint shows (#154)
        {"key": "research_tools", "label": "Research tools", "value": False},   # named by the Library's override (#180)
        {"key": "research_allowed", "label": "Research allowed", "value": ""},
    ],
    "series.list": [],
    "candidates.list": [],
    "items.list": [],
    "now.get": {"status": "idle", "question": "", "answer": "", "turn": 0, "cite_max": 0, "cite_notes": 0, "sources": [], "suggestions": []},
    "notes.get": {"text": "## Summary\nfake", "stale": False},
    "transcript.search": [],
}
if library:
    DATA["session.list"].append({"id": 3, "kind": "meeting", "title": "Quick sync", "started_at": "2026-10-29 08:00:00", "duration_seconds": 20, "line_count": 3})
if speakers_sc:
    DATA["session.list"].insert(0, {"id": 2, "kind": "meeting", "title": "Live sync", "started_at": "2026-10-30 10:00:00", "duration_seconds": 157, "line_count": 12})
    state.update(recording=True, meeting="2", since=int(time.time() * 1000) - 157_000)
if discard:
    DATA["session.list"].append({"id": 10, "kind": "meeting", "title": "Short test call", "started_at": "2026-10-29 07:00:00", "duration_seconds": 15, "line_count": 2})
if locked:
    settings["locked"] = ["chat_provider", "meeting_mode", "text_scale", "export_folder"]
settings.update(overlay_x=-1, overlay_y=-1, overlay_w=-1, overlay_h=-1, compact_x=-1, compact_y=-1, compact_w=-1, compact_h=-1, overlay_compact=compact_arg)
size = next((a.split("=")[1] for a in sys.argv if a.startswith("--size=")), "")   # --size=WxH: start with a non-default card
if size:
    settings.update(overlay_w=int(size.split("x")[0]), overlay_h=int(size.split("x")[1]))
# Round 5 protocol: in-memory profiles with documents.
profiles = [
    {"name": "Backend interview", "selected": True, "personal_context": "Senior backend engineer, 8 years of Rust and Kafka.", "meeting_context": "Interview for a staff platform role at Acme; expect system design questions.",
     "documents": [{"id": 1, "name": "cv.pdf", "chars": 5210}, {"id": 2, "name": "job-description.md", "chars": 2380}],
     "project_folder": "/home/demo/src/platform", "files": 412, "partial": False, "indexing": False, "error": None},   # #180
    {"name": "Weekly standup", "selected": False, "personal_context": "", "meeting_context": "", "documents": [], "project_folder": ""},
]
next_doc = [3]
DEFAULT_PROMPTS = {"answer": "default answer prompt", "live_answer": "default live answer prompt", "follow_up": "default follow-up prompt", "recap": "default recap prompt"}
prompts = {}
PRESETS = [
    {"preset": "openai", "name": "OpenAI", "kind": "chat", "endpoint": "https://api.openai.com/v1/chat/completions", "model": "gpt-4.1-mini", "needs_key": True, "local": False},
    {"preset": "anthropic", "name": "Anthropic", "kind": "chat", "endpoint": "https://api.anthropic.com/v1/messages", "model": "claude-sonnet-5-5", "needs_key": True, "local": False},
    {"preset": "lm-studio", "name": "LM Studio", "kind": "chat", "endpoint": "http://127.0.0.1:1234/v1/chat/completions", "model": "local-model", "needs_key": False, "local": True},
    {"preset": "openai-speech", "name": "OpenAI", "kind": "speech", "endpoint": "https://api.openai.com/v1/audio/transcriptions", "model": "gpt-transcribe", "needs_key": True, "local": False},
    {"preset": "groq-speech", "name": "Groq", "kind": "speech", "endpoint": "https://api.groq.com/openai/v1/audio/transcriptions", "model": "whisper-large-v3-turbo", "needs_key": True, "local": False},
]
CUSTOM_PROVIDERS = []
next_custom = [1]
if "--locked-use" in sys.argv:   # a custom provider is the Nix-fixed chat provider: Use and Remove must be off
    CUSTOM_PROVIDERS.append({"id": "custom-9", "name": "Fixed one", "kind": "chat", "custom": True, "model": "m", "endpoint": "https://example.test/v1", "has_key": True, "requires_key": True})
    settings.update(chat_provider="custom-9", locked=["chat_provider"])


def endpoint_ok(url):
    return url.startswith("https://") or url.startswith(("http://127.0.0.1", "http://localhost", "http://[::1]"))


def find_preset(slug, endpoint=""):
    matches = [p for p in PRESETS if p["preset"] == slug]
    if not matches:
        return None
    return next((p for p in matches if endpoint and p["endpoint"] == endpoint), matches[0])


def providers_cmd(cmd, a):
    """Returns (ok, data_or_error, changed_bool, extra_events) for presets.list and providers.add/update/remove/test."""
    if cmd == "presets.list":
        return True, PRESETS, False, []
    if cmd == "providers.list":
        return True, DATA["providers.list"] + CUSTOM_PROVIDERS, False, []
    if cmd == "providers.test":
        has_p, has_i = bool(a.get("preset")), bool(a.get("id"))
        if has_p == has_i:
            return False, "Specify either preset or id.", False, []
        ep = (a.get("endpoint") or "").strip()
        if ep and not endpoint_ok(ep):
            return True, {"ok": False, "message": "Endpoint must use https://, or http:// on localhost."}, False, []
        if has_i:
            row = next((c for c in CUSTOM_PROVIDERS if c["id"] == a["id"]), None)
            if row is None:
                return False, "Unknown provider.", False, []
            needs_key = row["requires_key"]
            has_key = bool(a.get("api_key")) or row["has_key"]
        else:
            pr = find_preset(a["preset"], ep)
            if pr is None:
                return False, "Unknown preset.", False, []
            needs_key = pr["needs_key"]
            has_key = bool(a.get("api_key"))
        if needs_key and not has_key:
            return True, {"ok": False, "message": "This authentication mode needs an API key."}, False, []
        return True, {"ok": True, "message": "Connection successful."}, False, []
    if cmd == "providers.add":
        ep_in = (a.get("endpoint") or "").strip()
        pr = find_preset(a.get("preset"), ep_in)
        if pr is None:
            return False, "Unknown preset.", False, []
        name = (a.get("name") or pr["name"]).strip() or pr["name"]
        model = (a.get("model") or pr["model"]).strip() or pr["model"]
        endpoint = ep_in or pr["endpoint"]
        if not endpoint_ok(endpoint):
            return False, "Endpoint must use https://, or http:// on localhost.", False, []
        has_key = bool(a.get("api_key"))
        if pr["needs_key"] and not has_key:
            return False, "API key is required.", False, []
        cid = "custom-%d" % next_custom[0]
        next_custom[0] += 1
        row = {"id": cid, "name": name, "kind": pr["kind"], "custom": True, "model": model, "endpoint": endpoint, "has_key": has_key, "requires_key": pr["needs_key"]}
        CUSTOM_PROVIDERS.append(row)
        MODELS[cid] = [model]
        return True, {"id": cid}, True, []
    if cmd == "providers.update":
        row = next((c for c in CUSTOM_PROVIDERS if c["id"] == a.get("id")), None)
        if row is None:
            return False, "Unknown provider.", False, []
        for field, label in (("name", "Enter a provider name."), ("model", "A custom chat provider needs a model."), ("endpoint", "Enter a valid endpoint.")):
            if field in a and not (a[field] or "").strip() and (field != "model" or row["kind"] == "chat"):
                return False, label, False, []
        if "endpoint" in a:
            ep = a["endpoint"].strip()
            if not endpoint_ok(ep):
                return False, "Endpoint must use https://, or http:// on localhost.", False, []
            row["endpoint"] = ep
            row["requires_key"] = not ep.startswith(("http://127.0.0.1", "http://localhost", "http://[::1]"))
        if "name" in a:
            row["name"] = a["name"].strip()
        if "model" in a and a["model"].strip():
            row["model"] = a["model"].strip()
            MODELS[row["id"]] = [row["model"]]
        if "api_key" in a:
            if a["api_key"] is None:
                row["has_key"] = False
            elif isinstance(a["api_key"], str) and a["api_key"] != "":
                row["has_key"] = True
        if row["requires_key"] and not row["has_key"]:
            return False, "This authentication mode needs an API key.", False, []
        return True, {}, True, []
    if cmd == "providers.remove":
        row = next((c for c in CUSTOM_PROVIDERS if c["id"] == a.get("id")), None)
        if row is None:
            return False, "Unknown provider.", False, []
        cid = row["id"]
        lck = settings.get("locked", [])
        for k in ("chat_provider", "live_provider", "speech_provider"):
            if settings.get(k) == cid and k in lck:
                return False, f"Set in Nix: '{k}' is fixed by programs.nixarchy-meetingai.settings.", False, []
        evs = []
        reset = False
        for k, dflt in (("chat_provider", "claude-sub"), ("live_provider", "claude-sub"), ("speech_provider", "parakeet-local")):
            if settings.get(k) == cid:
                settings[k] = dflt
                reset = True
        if reset:
            evs.append({"event": "settings", "settings": settings})
            evs.append({"event": "notice", "kind": "providers", "text": f"Removed {row['name']}; switched back to the default provider."})
        CUSTOM_PROVIDERS.remove(row)
        MODELS.pop(cid, None)
        return True, {}, True, evs
    return False, "bad request", False, []


def profile(name):
    return next((p for p in profiles if p["name"] == name), None)


WATCH_RULES = {}


def profiles_cmd(cmd, a):
    """Returns (ok, data_or_error) for profiles.* and prompts.* commands."""
    if cmd == "prompts.preview":
        k = str(a.get("kind", "live"))
        r = a.get("recipe")
        sys_txt = f"Preview system prompt ({k})" + (f" recipe={r}" if r is not None else "")
        return True, {"system": sys_txt, "user": "Preview user prompt [transcript]"}
    if cmd == "profiles.list":
        return True, profiles
    if cmd == "prompts.get":
        return True, {"text": prompts.get((a.get("mode"), a.get("kind")), DEFAULT_PROMPTS.get(a.get("kind"), ""))}
    if cmd == "prompts.set":
        prompts[(a.get("mode"), a.get("kind"))] = a.get("text", "")
        return True, {}
    if cmd == "prompts.reset":
        prompts.pop((a.get("mode"), a.get("kind")), None)
        return True, {}
    p = profile(a.get("name"))
    if cmd == "profiles.save":
        if p is None:
            p = {"name": a["name"], "selected": False, "personal_context": "", "meeting_context": "", "documents": [], "project_folder": ""}
            profiles.append(p)
        for k in ("personal_context", "meeting_context"):
            if k in a:
                p[k] = a[k]
        return True, {}
    if p is None:
        return False, "no such profile"
    if cmd == "profiles.select":
        for q in profiles:
            q["selected"] = q is p
    elif cmd == "profiles.rename":
        p["name"] = a["new_name"]
    elif cmd == "profiles.delete":
        profiles.remove(p)
    elif cmd == "profiles.attach":
        p["documents"].insert(0, {"id": next_doc[0], "name": os.path.basename(a["path"]), "chars": 1000})
        next_doc[0] += 1
    elif cmd == "profiles.folder":
        path = a.get("path", "").strip()
        if path and not path.startswith("/"):
            return False, "Choose a folder by its full path."
        p["project_folder"] = path
        p.update(files=3 if path else None, partial=False, indexing=False, error=None)
    elif cmd == "profiles.detach":
        p["documents"] = [d for d in p["documents"] if d["id"] != a["id"]]
    elif cmd == "profiles.watch_rules":
        return True, list(WATCH_RULES.get(p["name"], []))
    elif cmd == "profiles.set_watch_rules":
        rules = a.get("rules", [])
        if len(rules) > 50:
            return False, "A profile can have at most 50 watch rules."
        for idx, rule in enumerate(rules, 1):
            words = [w for w in rule.get("words", []) if str(w).strip()]
            pat = rule.get("pattern")
            if not words and (pat is None or str(pat) == ""):
                return False, f"Watch rule {idx} needs at least one word or a pattern."
            if pat is not None:
                if str(pat).strip() == "":
                    return False, f"The pattern in watch rule {idx} is empty."
                if len(str(pat)) > 500:
                    return False, f"The pattern in watch rule {idx} must be at most 500 characters."
                try:
                    re.compile(str(pat))
                except re.error:
                    return False, f"The pattern in watch rule {idx} is invalid or too complex."
        WATCH_RULES[p["name"]] = rules
    return True, {}


if live:
    settings["meeting_mode"] = "team_meeting" if team else "interviewer" if iv else "interview"
if iv:
    state.update(recording=False, since=0, candidate="c1", consent=False)
    CANDS = {"c1": {"row": {"id": "c1", "name": "Dana Whitfield", "local_only": False, "meeting_id": None, "created_at": "2026-10-27 09:00:00"},
                    "docs": [{"id": "d1", "kind": "cv", "name": "dana-cv.pdf", "chars": 5210}, {"id": "d2", "kind": "job", "name": "staff-platform.md", "chars": 2380}],
                    "qs": [{"id": "q%d" % n, "text": t, "source": src, "competency": c, "status": st, "note": note, "position": n}
                           for n, (t, src, c, st, note) in enumerate([
                               ("Walk me through the Kafka migration you led.", "Led the migration of 40 services to Kafka", "Technical depth", "covered", "Cut lag from 9 min to 40 s; owned the rollout plan."),
                               ("What was your part in the on-call redesign?", "Redesigned the on-call rotation", "Ownership", "asked", ""),
                               ("How did you decide what to leave out of the first release?", "Scoped the v1 release", "Prioritisation", "asked", "Dropped multi-region; shipped single-region first."),
                               ("Tell me about a disagreement with another team.", "Worked across four product teams", "Collaboration", "skipped", ""),
                               ("How do you measure the reliability of a platform?", "Defined SLOs for the ingestion platform", "Technical depth", "planned", ""),
                               ("What did you mentor others on?", "Mentored three junior engineers", "Leadership", "planned", ""),
                               ("Describe an incident you handled end to end.", "Incident commander for two sev-1 outages", "Ownership", "planned", ""),
                               ("What would you change in this role's first 90 days?", "Own the platform roadmap", "Role fit", "planned", ""),
                           ])]}}
    DATA["candidates.list"] = [CANDS["c1"]["row"]]
    DATA["items.list"] = []
if team or voice_command_sc:
    state["series"] = "s1"
    state["meeting"] = "m2"
    DATA["series.list"] = [{"id": "s1", "name": "Weekly platform sync", "created_at": "2026-10-01 09:00:00"}]
    ITEMS = [
        {"id": "i1", "meeting_id": "m2", "series_id": "s1", "kind": "action", "text": "Pad the migration by two days", "owner": "Sam", "due": "Tuesday", "status": "open", "source_line": 3, "t0": 125.0, "origin_item": "e1", "origin_text": "Write the migration runbook", "draft": 1, "created_at": "2026-10-27 10:02:00"},
        {"id": "i2", "meeting_id": "m2", "series_id": "s1", "kind": "decision", "text": "Ship next Tuesday if QA signs off", "owner": None, "due": None, "status": "open", "source_line": 2, "t0": 70.0, "origin_item": None, "draft": 1, "created_at": "2026-10-27 10:03:00"},
        {"id": "i3", "meeting_id": "m2", "series_id": "s1", "kind": "question", "text": "Who owns the lag alert?", "owner": None, "due": None, "status": "open", "source_line": 5, "t0": 190.5, "origin_item": None, "draft": 0, "created_at": "2026-10-27 10:04:00"},
        {"id": "i4", "meeting_id": "m2", "series_id": "s1", "kind": "action", "text": "Share the QA checklist", "owner": "Alex", "due": None, "status": "done", "source_line": 4, "t0": 160.0, "origin_item": None, "draft": 0, "created_at": "2026-10-27 10:05:00"},
        {"id": "i5", "meeting_id": "m2", "series_id": "s1", "kind": "action", "text": "Check the status page sometime", "owner": None, "due": None, "status": "open", "source_line": 6, "t0": 200.0, "origin_item": None, "draft": 0, "minor": True, "created_at": "2026-10-27 10:06:00"},
    ]
    if team_minor:
        for i in ITEMS:
            if i["kind"] == "action":
                i["minor"] = True
    DATA["items.list"] = ITEMS
    DATA["last_time.get"] = {"meeting": "m1", "title": "Platform sync, 20 Oct", "started_at": "2026-10-20 10:00:00", "recap": "## Recap\nAgreed to **review the Kafka migration** this week.", "items": [{"id": "e1", "kind": "action", "text": "Write the migration runbook", "status": "open"}]}
SERIES = {
    "1": {"series": None, "suggestion": {"existing": None, "name": "Fake standup", "earlier": 2}},
    "3": {"series": None, "suggestion": {"existing": {"id": "s9", "name": "Quick sync series"}, "name": "Quick sync", "earlier": 0}},
}
LOCK = threading.Lock()
PROVIDER = {"provider": "claude-sub", "model": "haiku"}


def iv_cmd(cmd, a):
    """Returns (ok, data_or_error, candidate_to_announce) for candidate.*, candidates.* and questions.*."""
    c = CANDS.get(a.get("id") or a.get("candidate"))
    q = next((q for k in CANDS.values() for q in k["qs"] if q["id"] == a.get("id")), None)
    if cmd == "candidate.create":
        cid = "c%d" % (len(CANDS) + 1)
        CANDS[cid] = {"row": {"id": cid, "name": a["name"], "local_only": False, "meeting_id": None, "created_at": "2026-10-27 11:00:00"}, "docs": [], "qs": []}
        DATA["candidates.list"] = [k["row"] for k in CANDS.values()]
        return True, CANDS[cid]["row"], None
    if cmd == "candidates.list":
        return True, DATA["candidates.list"], None
    if c is None and cmd.startswith("candidate"):
        return False, "no such candidate", None
    if cmd == "candidate.get":
        return True, {"candidate": c["row"], "documents": c["docs"], "questions": sorted(c["qs"], key=lambda x: x["position"])}, None
    if cmd == "candidate.attach":
        d = {"id": "d%d" % next_doc[0], "kind": a["kind"], "name": os.path.basename(a["path"]), "chars": 1000}
        next_doc[0] += 1
        c["docs"] = [x for x in c["docs"] if x["kind"] != a["kind"]] + [d]
        return True, d, None
    if cmd == "candidate.local_only":
        c["row"]["local_only"] = a["on"]
        return True, c["row"], None
    if cmd == "candidates.delete.preview":
        data = {"path": "/tmp/candidate-preview", "token": "candidate-version"} if delete_export else {"path": None, "token": None}
        return True, data, None
    if cmd == "candidates.delete":
        if delete_export and a.get("token") != "candidate-version":
            return False, "missing candidate token", None
        del CANDS[a["id"]]
        DATA["candidates.list"] = [k["row"] for k in CANDS.values()]
        if delete_export:
            return True, {"deleted": True, "cleanup": {"removed": ["notes.md"], "retained": ["user.md"]}}, None
        return True, {}, None
    if cmd == "questions.generate":
        return True, {"questions": c["qs"], "dropped": 2}, c["row"]["id"]
    if cmd == "questions.add":
        q = {"id": "q%d" % next_doc[0], "text": a["text"], "source": a.get("source", ""), "competency": a.get("competency"), "status": "planned", "note": "", "position": len(c["qs"])}
        next_doc[0] += 1
        c["qs"].append(q)
        return True, q, c["row"]["id"]
    owner = next((k for k in CANDS.values() if q in k["qs"]), None)
    if cmd == "questions.update" and q:
        q.update({k: v for k, v in a.items() if k != "id"})
        return True, q, owner["row"]["id"]
    if cmd == "questions.delete" and q:
        owner["qs"].remove(q)
        return True, {}, owner["row"]["id"]
    if cmd == "questions.reorder":
        for n, i in enumerate(a["ids"]):
            next(x for x in c["qs"] if x["id"] == i)["position"] = n
        return True, {}, c["row"]["id"]
    return False, "bad request", None


def log(line):
    with LOCK, open(log_path, "a") as f:
        f.write(line + "\n")


def cast(obj):
    for h in list(HANDLERS):
        h.send(obj)


class Handler(socketserver.StreamRequestHandler):
    def setup(self):
        super().setup()
        HANDLERS.add(self)

    def finish(self):
        HANDLERS.discard(self)
        super().finish()

    def send(self, obj):
        try:
            self.wfile.write((json.dumps(obj) + "\n").encode())
            self.wfile.flush()
        except OSError:
            pass

    def stream_stale(self):
        time.sleep(0.3)
        self.send({"event": "answer.started", "turn": 1, "question": "old?", "automatic": False, "cite_max": 0, "cite_notes": 0, **PROVIDER})
        self.send({"event": "answer.started", "turn": 2, "question": "new?", "automatic": False, "cite_max": 0, "cite_notes": 0, **PROVIDER})
        self.send({"event": "answer.delta", "turn": 2, "text": "NEW", **PROVIDER})
        self.send({"event": "answer.delta", "turn": 1, "text": "OLD", **PROVIDER})
        self.send({"event": "answer.error", "turn": 1, "message": "late failure", **PROVIDER})
        self.send({"event": "answer.done", "turn": 1, **PROVIDER})

    def stream_grounded(self):
        time.sleep(0.3)
        self.send({"event": "settings", "settings": settings})
        self.send({"event": "state", **state})
        GROUND_NOW.update(status="writing", question="What is the plan?", answer="", turn=1, cite_max=1, cite_notes=1, sources=[], suggestions=[])
        self.send({"event": "answer.started", "turn": 1, "question": "What is the plan?", "automatic": True, "cite_max": 1, "cite_notes": 1, **PROVIDER})
        GROUND_NOW["answer"] = "Launch Friday [1] after the earlier notes [N1]."
        self.send({"event": "answer.delta", "turn": 1, "text": "Launch Friday [1] after the earlier notes [N1].", **PROVIDER})
        GROUND_NOW.update(status="ready", sources=GROUND_SOURCES, suggestions=["Current suggestion"])
        self.send({"event": "answer.sources", "turn": 1, "sources": GROUND_SOURCES})
        self.send({"event": "answer.done", "turn": 1, **PROVIDER})
        self.send({"event": "suggestion", "turn": 1, "text": "Current suggestion"})
        NEXT_TURN.wait(12)
        GROUND_NOW.update(status="writing", question="Anything else?", answer="", turn=2, cite_max=1, cite_notes=1, sources=[], suggestions=[])
        self.send({"event": "answer.started", "turn": 2, "question": "Anything else?", "automatic": True, "cite_max": 1, "cite_notes": 1, **PROVIDER})
        GROUND_NOW["answer"] = "No new evidence."
        self.send({"event": "answer.delta", "turn": 2, "text": "No new evidence.", **PROVIDER})
        GROUND_NOW.update(status="ready", suggestions=["Current follow-up"])
        self.send({"event": "answer.sources", "turn": 2, "sources": []})
        self.send({"event": "answer.done", "turn": 2, **PROVIDER})
        self.send({"event": "suggestion", "turn": 1, "text": "STALE SUGGESTION"})
        self.send({"event": "suggestion", "turn": 2, "text": "Current follow-up"})

    def stream_lines(self):
        time.sleep(0.3)
        self.send({"event": "settings", "settings": settings})
        self.send({"event": "state", **state})
        self.send({"event": "transcript.final", "id": "live-short", "who": "system", "speaker": "Sam", "speaker_key": "0", "text": "Shortened live line", "t0": 180.0, "t1": 184.0, "edited": False, "bookmarked": False, "shortened": True})
        self.send({"event": "answer.started", "turn": 1, "question": "Initial question?", "automatic": True, "cite_max": 1, "cite_notes": 0, **PROVIDER})
        self.send({"event": "answer.delta", "turn": 1, "text": "Initial answer [1].", **PROVIDER})
        self.send({"event": "answer.sources", "turn": 1, "sources": [{"kind": "line", "id": "line-1", "t0": 65.0, "t1": 69.0, "speaker": "Sam", "snippet": "Misheard Kafka lag"}]})
        self.send({"event": "answer.done", "turn": 1, **PROVIDER})

    def stream_desktop(self):
        """--desktop: one plain and one shortened line, and an answer that keeps streaming."""
        time.sleep(0.3)
        self.send({"event": "settings", "settings": settings})
        self.send({"event": "state", **state})
        self.send({"event": "transcript.final", "id": "desk-1", "who": "system", "speaker": "Sam", "speaker_key": "0", "text": "Ship the beta on Thursday", "t0": 10.0, "t1": 12.0, "edited": False, "bookmarked": False})
        self.send({"event": "transcript.final", "id": "desk-long", "who": "mic", "speaker": "", "speaker_key": "", "text": "Long preview\n[Line shortened in the live view; the complete original is saved.]", "t0": 20.0, "t1": 40.0, "edited": False, "bookmarked": False, "shortened": True})
        self.send({"event": "answer.started", "turn": 1, "question": "What is the plan?", "automatic": True, "cite_max": 0, "cite_notes": 0, **PROVIDER})
        self.send({"event": "answer.delta", "turn": 1, "text": "Ship it **Thursday**.", **PROVIDER})   # no answer.done: still streaming

    def reask_tail(self, question):
        """--reask: the late tail of turn 1 arrives before the new question's answer.started."""
        time.sleep(0.2)
        self.send({"event": "answer.delta", "turn": 1, "text": "OLDTAIL", **PROVIDER})
        time.sleep(0.2)
        self.send({"event": "answer.started", "turn": 2, "question": question, "automatic": False, "cite_max": 0, "cite_notes": 0, **PROVIDER})
        self.send({"event": "answer.delta", "turn": 2, "text": "NEW", **PROVIDER})
        self.send({"event": "answer.done", "turn": 2, **PROVIDER})

    def stream(self):
        time.sleep(0.3)
        if not slow:
            self.send({"event": "settings", "settings": settings})
        self.send({"event": "session.reset"})
        self.send({"event": "history", "rows": [{"who": "question", "text": "old q"}, {"who": "answer", "text": "old a"}]})
        self.send({"event": "transcript.final", "id": "default-1", "who": "system", "speaker": "Alex", "speaker_key": "0", "text": "What is the plan?", "t0": 0, "t1": 2})
        self.send({"event": "transcript.partial", "who": "mic", "speaker": "", "speaker_key": "", "text": "We should", "t0": 2, "t1": 3})
        for who, speaker, text, t0, t1 in [
            ("mic", "", "I think we can ship this on Friday if QA signs off, but the migration needs another look.", 3, 6),
            ("system", "Sam", "Agreed. Last time the migration took two days longer than planned, so let us pad it.", 6, 9),
            ("mic", "", "Fine, let us say next Tuesday.", 9, 11),
            ("mic", "", "Coffee is ready in the kitchen.", 11, 13),
        ]:
            self.send({"event": "transcript.final", "id": "default-%d" % (t0 + 1), "who": who, "speaker": speaker, "speaker_key": "0" if who == "system" else "", "text": text, "t0": t0, "t1": t1})
        self.send({"event": "transcript.relabel", "meeting": state.get("meeting", ""), "t0": 11, "t1": 13, "who": "room"})
        self.send({"event": "notice", "text": "An agent started recording"})
        if providers and not NOTICED:   # the daemon tells its first client, once
            NOTICED.append(1)
            self.send({"event": "notice", "kind": "providers", "text": "Removed the stored Gemini API key; Gemini now runs through Antigravity (sign in with `agy`)."})
        self.send({"event": "answer.started", "turn": 1, "question": "What is the plan?", "automatic": True, "cite_max": 0, "cite_notes": 0, **PROVIDER})
        for word in ["Ship ", "it ", "**next Tuesday**.\n\n", "- QA sign-off first\n", "- Pad the migration by two days\n"]:
            self.send({"event": "answer.delta", "turn": 1, "text": word, **PROVIDER})
        self.send({"event": "answer.done", "turn": 1, **PROVIDER})
        self.send({"event": "suggestion", "turn": 1, "text": "Who owns it?"})
        if export_ask:
            self.send({"event": "export.folder_needed", "meeting": "1"})

    def say(self, who, speaker, text, t0, pace=0.12):
        words = text.split()
        for n in range(1, len(words)):
            self.send({"event": "transcript.partial", "who": who, "speaker": speaker, "speaker_key": "0" if who == "system" else "", "text": " ".join(words[:n]), "t0": t0, "t1": t0 + n * 0.4})
            time.sleep(pace)
        self.send({"event": "transcript.final", "id": "live-%d" % (len(SPOKEN) + 1), "who": who, "speaker": speaker, "speaker_key": "0" if who == "system" else "", "text": text, "t0": t0, "t1": t0 + len(words) * 0.4})
        SPOKEN.append({"line": len(SPOKEN) + 1, "id": "live-%d" % (len(SPOKEN) + 1), "who": who, "speaker": speaker, "speaker_key": "0" if who == "system" else "", "text": text, "t0": t0, "t1": t0 + len(words) * 0.4})

    def levels(self):
        n = 0
        while state["recording"]:
            n += 1
            self.send({"event": "levels", "mic": abs(math.sin(n * 0.7)) * 0.8, "system": abs(math.sin(n * 0.3 + 1)) * 0.6})
            time.sleep(0.2)

    def stream_live(self):
        time.sleep(0.3)
        self.send({"event": "settings", "settings": settings})
        self.send({"event": "state", **state})
        threading.Thread(target=self.levels, daemon=True).start()
        if k8s:
            return self.stream_k8s()
        if team:
            return self.stream_team()
        if iv:
            return   # the call starts with record.start
        self.say("system", "Priya", "Thanks for joining. Can you walk us through how you would design the ingestion pipeline?", 740, 0.05)
        self.say("mic", "", "Sure. I would start with an event queue in front of the workers so producers never block.", 748, 0.05)
        self.say("system", "Priya", "Okay. And how would you handle a consumer that falls behind for an hour?", 756)
        time.sleep(0.6)  # Balanced pacing: answer after the question settles
        emit = cast if drop else self.send
        ANSWER.update(question="And how would you handle a consumer that falls behind for an hour?", body="", streaming=True)
        emit({"event": "answer.started", "turn": 1, "question": ANSWER["question"], "automatic": True, "cite_max": 0, "cite_notes": 0, **PROVIDER})
        answer = ["**Talking points**\n\n", "- Lag is visible: alert on ", "consumer lag, not CPU.\n", "- Scale out consumers ", "per partition; ", "the queue keeps ", "ordering per key.\n", "- If it is a poison message, ", "park it in a ", "dead-letter queue and move on.\n\n", "*Mention:* you did this at your last job ", "with Kafka lag alerts. See the ", "[Kafka docs](https://kafka.apache.org/documentation/)."]
        for n, chunk in enumerate(answer):
            ANSWER["body"] += chunk
            emit({"event": "answer.delta", "turn": 1, "text": chunk, **PROVIDER})
            time.sleep(0.25)
            if drop and not dropped[0] and n == 3:   # mid-answer: cut this connection; the answer goes on
                dropped[0] = True
                self.request.shutdown(socket.SHUT_RDWR)
        ANSWER["streaming"] = False
        emit({"event": "answer.done", "turn": 1, **PROVIDER})
        ANSWER["suggestions"] = ["Give a concrete lag number", "Ask how they monitor today", "Explain back-pressure"]
        for s in ANSWER["suggestions"]:
            emit({"event": "suggestion", "turn": 1, "text": s})
        if drop:
            return
        self.say("mic", "", "Good question. First I would make the lag visible", 766, 0.3)
        time.sleep(1.2)
        self.typed("What should I say?")

    def stream_resume(self):
        """After a dropped connection: like the real daemon, send nothing but the settings and state. The client asks transcript.get and now.get itself."""
        time.sleep(0.3)
        self.send({"event": "settings", "settings": settings})
        self.send({"event": "state", **state})

    def stream_voice(self):
        time.sleep(0.3)
        self.send({"event": "settings", "settings": settings})
        self.send({"event": "state", **state})
        self.send({"event": "transcript.final", "id": "voice-1", "who": "mic", "speaker": "", "speaker_key": "", "text": "My own first line", "t0": 5.5, "t1": 8.0})
        self.send({"event": "transcript.final", "id": "voice-2", "who": "mic", "speaker": "", "speaker_key": "", "text": "Someone else in the room", "t0": 5.5, "t1": 8.0})
        self.send({"event": "transcript.relabel", "meeting": "m1", "t0": 5.5, "t1": 8.0, "who": "room"})
        self.send({"event": "transcript.final", "id": "voice-3", "who": "room", "speaker": "", "speaker_key": "", "text": "Direct room line", "t0": 8.5, "t1": 10.0})

    def stream_iv_call(self):
        """After record.start: the candidate answers, then one automatic probe grounded in a quote."""
        self.send({"event": "state", **state})
        self.say("system", "Dana", "I led the Kafka migration, forty services over six months, and cut consumer lag from nine minutes to forty seconds.", 12, 0.02)
        self.say("mic", "", "What was your part in the cutover itself?", 20, 0.02)
        time.sleep(0.4)
        self.send({"event": "answer.started", "turn": 1, "question": "", "automatic": True, "cite_max": 0, "cite_notes": 0, **PROVIDER})
        for chunk in ["**Probes**\n\n", "- \u201ccut consumer lag from nine minutes to forty seconds\u201d: what did you change to get that?\n", "- \u201cforty services over six months\u201d: how did you order the rollout?\n"]:
            self.send({"event": "answer.delta", "turn": 1, "text": chunk, **PROVIDER})
            time.sleep(0.1)
        self.send({"event": "answer.done", "turn": 1, **PROVIDER})

    def stream_team(self):
        self.send({"event": "items.updated", "meeting": "m2"})
        self.say("system", "Priya", "Did anyone finish the migration runbook from last week?", 740, 0.05)
        self.say("mic", "", "Almost, I will send it today.", 748, 0.05)
        time.sleep(0.5)
        self.send({"event": "earlier_item", "item": {"id": "e1", "kind": "action", "text": "Write the migration runbook", "created_at": "2026-10-20 10:00:00", "status": "open"}, "quote": "I will send it today.", "line": 2, "meeting": "m2", "new_item": "i1"})

    def stream_k8s(self):
        question = "Explain k8s and how it is working?"
        self.say("system", "Priya", question, 740, 0.12)
        time.sleep(0.6)
        provider = {"provider": "claude-sub", "model": "haiku"}
        self.send({"event": "answer.started", "turn": 1, "question": question, "automatic": True, "cite_max": 0, "cite_notes": 0, **provider})
        answer = open(next(f for f in (os.path.join(FIXTURES, n) for n in ("k8s-live-answer.md", "k8s-answer.md")) if os.path.exists(f))).read()
        for i in range(0, len(answer), 24):   # about 8 s end to end, like a streaming model
            self.send({"event": "answer.delta", "turn": 1, "text": answer[i:i + 24], **provider})
            time.sleep(0.08)
        self.send({"event": "answer.done", "turn": 1, **provider})
        for text in json.load(open(os.path.join(FIXTURES, "k8s-suggestions.json"))):
            self.send({"event": "suggestion", "turn": 1, "text": text})

    def typed(self, question, line_id=None):
        """A typed question: started carries it, then deltas, done, and at most 3 follow-ups."""
        time.sleep(0.2)
        typed_provider = {"provider": "claude-sub", "model": "sonnet"}
        turn = next(TURNS)   # like the daemon: every question is a new turn
        qrow = next((r for r in LINE_ROWS if r["id"] == line_id), None) if line_id else None
        self.send({"event": "answer.started", "turn": turn, "question": question, "automatic": False, "cite_max": 1 if qrow else 0, "cite_notes": 0, **typed_provider})
        if err:
            time.sleep(4)
            return self.send({"event": "answer.error", "turn": turn, "message": "claude: the provider did not answer within 30 s", **typed_provider})
        if qrow:
            self.send({"event": "answer.delta", "turn": turn, "text": "About that moment [1].", **typed_provider})
            self.send({"event": "answer.sources", "turn": turn, "sources": [{"kind": "line", "id": qrow["id"], "t0": qrow["t0"], "t1": qrow["t1"], "speaker": qrow["speaker"], "snippet": qrow["text"]}]})
            self.send({"event": "answer.done", "turn": turn, **typed_provider})
            return
        for chunk in ["Say the number first: ", "**under a minute of lag** ", "is fine, past ten minutes ", "you page someone."]:
            self.send({"event": "answer.delta", "turn": turn, "text": chunk, **typed_provider})
            time.sleep(0.25)
        self.send({"event": "answer.done", "turn": turn, **typed_provider})
        for s in ["Who owns the alert?", "What is the retry policy?", "How do you replay?"]:
            self.send({"event": "suggestion", "turn": turn, "text": s})

    def stream_discard(self):   # one event every 1.5 s: delete, tracked export (absent from session.list), refused, kept
        for m in (10, 99, 98, 97):
            time.sleep(1.5)
            self.send({"event": "meeting.discardable", "meeting": m})

    def handle(self):
        try:
            self.serve()
        except OSError:   # the client went away
            pass

    def serve(self):
        for raw in self.rfile:
            req = json.loads(raw)
            cmd = req["cmd"]
            if req.get("origin") != "shell":
                log(f"BAD_ORIGIN {cmd} {req.get('origin')!r}")
                self.send({"id": req.get("id"), "ok": False, "error": "missing origin shell"})
                os._exit(1)
            log(cmd + (" " + str(req.get("args", {}).get("key")) if cmd == "settings.set" else " " + str(req.get("args", {}).get("language")) if cmd == "meeting.language.set" else "") + (" title=" + str(req.get("args", {}).get("title", "")) + (" new" if req.get("args", {}).get("new") else "") + " reason=" + ("call" if req.get("args", {}).get("reason") == "call" else "user") if cmd == "record.start" else "") + (" reason=" + str(req.get("args", {}).get("reason")) if cmd == "record.stop" and req.get("args", {}).get("reason") else "") + (" gen=" + str(req.get("args", {}).get("gen")) if cmd == "record.keep" else "") + (" line=" + str(req.get("args", {}).get("line")) + " text=" + str(req.get("args", {}).get("text", "")) if cmd == "chat.send" and req.get("args", {}).get("line") else " text=" + str(req.get("args", {}).get("text", "")) if cmd == "chat.send" else "") + (" app_request" if cmd == "chat.send" and req.get("args", {}).get("app_request") else ""))
            if grounded and cmd in ("test.ask_error", "test.ask_slow", "test.ask_series"):   # #132
                ASK[cmd[len("test.ask_"):]] = bool(req.get("args", {}).get("on", True))
                self.send({"id": req["id"], "ok": True, "data": {}})
                continue
            if cmd == "test.cast":
                cast(req.get("args", {}).get("event", {}))
                self.send({"id": req["id"], "ok": True, "data": {}})
                continue
            if desktop and cmd.startswith("test."):
                a = req.get("args", {})
                if cmd == "test.cast":
                    cast(a["event"])
                elif cmd == "test.refuse_summary":
                    DESK["refuse_summary"] = bool(a.get("on"))
                elif cmd == "test.action":   # what the notify-send stub prints next ("" = dismissed)
                    with open(os.environ["NOTIFY_ACTION_FILE"], "w") as f:
                        f.write(str(a.get("id", "")))
                elif cmd == "test.recording":
                    state["recording"] = bool(a.get("on"))
                    if not state["recording"]:
                        state["split"] = None   # as the daemon: a boundary is offered only while recording
                    cast({"event": "state", **state})
                elif cmd == "test.brief_kind":   # series | oneoff | nohistory | stale
                    DESK["brief"] = str(a.get("kind"))
                elif cmd == "test.gmail_ready":   # #154: gog signed in with Gmail
                    state["gmail_drafts_ready"] = bool(a.get("on"))
                    cast({"event": "state", **state})
                elif cmd == "test.now":   # #154: what now.get answers to a fresh client
                    DESK["now"] = a
                elif cmd == "test.split":   # #112: a calendar boundary was marked in the recording
                    state["split"] = a.get("split")
                    cast({"event": "state", **state})
                elif cmd == "test.series":   # the session's series, so a team overlay asks last_time.get
                    state["series"] = a.get("id")
                    cast({"event": "state", **state})
                self.send({"id": req["id"], "ok": True, "data": {}})
                continue
            if desktop and cmd == "gmail.draft":   # #154: logged, never sent anywhere
                log("payload gmail.draft " + json.dumps(req.get("args", {}), sort_keys=True))
                self.send({"id": req["id"], "ok": True, "data": {"to": 2}})
                continue
            if desktop and cmd == "now.get" and DESK.get("now"):
                self.send({"id": req["id"], "ok": True, "data": DESK["now"]})
                continue
            if desktop and cmd == "brief.get":   # #130: the pending brief, by kind
                a = req.get("args", {})
                log("payload brief.get " + json.dumps(a, sort_keys=True))
                ev = {"key": a.get("key"), "title": "Weekly sync", "start": int(time.time() * 1000) + 300000, "attendees": ["Dev One", "Dev Two"]}
                series = {"id": "s1", "name": "Weekly sync"}
                kind = DESK["brief"]
                if kind == "stale":
                    data = {"event": None, "series": None, "last": None}
                elif kind == "oneoff":
                    data = {"event": {**ev, "title": "Intro call", "attendees": []}, "series": None, "last": None}
                elif kind == "nohistory":
                    data = {"event": ev, "series": series, "last": {"meeting": None, "title": None, "started_at": None, "recap": "", "items": []}}
                else:
                    data = {"event": ev, "series": series, "last": {"meeting": "m1", "title": "Weekly sync", "started_at": "2026-12-01 10:00:00", "recap": "Brief recap text", "items": [{"id": "e1", "kind": "action", "text": "Send the deck", "status": "open"}]}}
                self.send({"id": req["id"], "ok": True, "data": data})
                continue
            if desktop and cmd == "last_time.get":   # late, and with a recap the brief must never show
                reply = {"id": req["id"], "ok": True, "data": {"meeting": "m9", "title": "Late", "started_at": "2026-11-01 10:00:00", "recap": "LATE RECAP", "items": []}}
                threading.Timer(0.6, self.send, args=(reply,)).start()
                continue
            if desktop and cmd == "notes.summary":
                log("payload notes.summary " + json.dumps(req.get("args", {}), sort_keys=True))
                self.send({"id": req["id"], "ok": False, "error": "local_only: this meeting's notes stay on this machine."} if DESK["refuse_summary"] else {"id": req["id"], "ok": True, "data": {"text": "Invented recap body"}})
                continue
            if desktop and cmd == "transcript.get":
                hit = req.get("args", {}).get("around") == "desk-long"
                self.send({"id": req["id"], "ok": True, "data": {"meeting": "m1", "lines": [{"line": 2, "id": "desk-long", "who": "mic", "speaker": "", "speaker_key": "", "text": "Full saved long line", "t0": 20.0, "t1": 40.0}] if hit else []}})
                continue
            if bar and cmd in ("record.pause", "chat.catch_up", "chat.ask_recent", "bookmark.now", "test.bar", "test.answer_done", "test.fail"):
                a = req.get("args", {})
                log("payload " + cmd + " " + json.dumps(a, sort_keys=True))
                now_ms = int(time.time() * 1000)
                err_text = None
                if cmd == "record.pause" and not state["recording"]:
                    err_text = "Not recording"
                elif BAR_FAIL[0] and cmd in ("chat.catch_up", "chat.ask_recent", "bookmark.now"):
                    err_text = "Nothing to catch up on yet" if cmd == "chat.catch_up" else "Nothing has been said yet"
                if err_text:
                    self.send({"id": req["id"], "ok": False, "error": err_text})
                    continue
                data = {}
                if cmd == "record.pause":
                    if a.get("on") and not state["paused"]:
                        state.update(paused=True, paused_at=now_ms)
                    elif not a.get("on") and state["paused"]:
                        state.update(paused=False, paused_ms=state["paused_ms"] + now_ms - state["paused_at"], paused_at=0)
                    data = state
                elif cmd in ("chat.catch_up", "chat.ask_recent"):
                    data = {"turn": next(TURNS)}
                elif cmd == "bookmark.now":
                    data = {"line": "line-1"}
                elif cmd == "test.bar":
                    state.update(a)
                elif cmd == "test.fail":
                    BAR_FAIL[0] = a.get("on") is True
                self.send({"id": req["id"], "ok": True, "data": data})
                if cmd == "test.answer_done":
                    cast({"event": "answer.done"})
                elif cmd in ("record.pause", "test.bar"):
                    cast({"event": "state", **state})
                continue
            if cmd == "meeting.language.set":
                code = req.get("args", {}).get("language") or None
                names = {l["code"]: l["name"] for l in state["languages"]}
                state.update(meeting_language=code, meeting_language_label=names.get(code or "en", "English"))
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "state", **state})
                continue
            if cmd == "test.limit":   # the daemon sets at_limit when capture reaches 60 while on
                state["autoshots"] = {"on": False, "count": 60, "at_limit": True, "paused": None}
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "state", **state})
                continue
            if cmd == "test.pause":
                state["autoshots"] = {"on": True, "count": 12, "at_limit": False, "paused": req.get("args", {}).get("paused", "window_closed")}
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "state", **state})
                continue
            if cmd in ("test.new_call", "test.manual_drain"):
                handoff = cmd == "test.new_call"
                FINISH[0] = time.time() + req.get("args", {}).get("finish_ms", 2500) / 1000
                state.update(recording=False, finishing=True, stopping=None, inactivity_chip=None, handoff=None, handoff_pending=handoff)
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "state", **state})
                def ready(handoff=handoff):
                    time.sleep(max(FINISH[0] - time.time(), 0))
                    if handoff:
                        HANDOFFS[0] += 1
                    state.update(finishing=False, handoff=HANDOFFS[0] if handoff else None, handoff_pending=False)
                    cast({"event": "state", **state})
                threading.Thread(target=ready, daemon=True).start()
                continue
            if cmd == "record.start" and time.time() < FINISH[0]:
                log("REFUSED")
                self.send({"id": req["id"], "ok": False, "error": "the previous meeting is still being saved"})
                continue
            if cmd == "test.window":
                a = req.get("args", {})
                state["call_window"] = {"state": a.get("state", "none"), "class": a.get("class", "")}
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "state", **state})
                continue
            if cmd == "autoshots.start":   # the first start is refused, as when there is no meeting window
                AUTO[0] += 1
                if state["autoshots"]["at_limit"]:
                    self.send({"id": req["id"], "ok": False, "error": "This meeting has reached its limit of 60 automatic screenshots."})
                elif AUTO[0] == 1:
                    self.send({"id": req["id"], "ok": False, "error": "no meeting window"})
                else:
                    state["autoshots"] = {"on": True, "count": 12, "at_limit": False, "paused": None}
                    self.send({"id": req["id"], "ok": True, "data": {}})
                    cast({"event": "state", **state})
                continue
            if cmd == "autoshots.stop":   # the real stop clears to off; it never sets at_limit
                state["autoshots"] = {"on": False, "count": 0, "at_limit": False, "paused": None}
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "state", **state})
                continue
            if cmd == "screenshots.list":
                a = req.get("args", {})
                rows = [r for r in SHOTS if str(r["meeting"]) == str(a.get("meeting"))]
                self.send({"id": req["id"], "ok": True, "data": [{k: v for k, v in r.items() if k != "meeting"} for r in rows]})
                continue
            if cmd == "screenshots.get":
                row = next((r for r in SHOTS if r["id"] == req.get("args", {}).get("id")), None)
                if row is None:
                    self.send({"id": req["id"], "ok": False, "error": "no such screenshot"})
                else:
                    self.send({"id": req["id"], "ok": True, "data": {"id": row["id"], "mime": row["mime"], "data": PNG}})
                continue
            if cmd == "screenshots.delete":   # the first delete's export refresh fails; the row is gone either way
                SHOTS[:] = [r for r in SHOTS if r["id"] != req.get("args", {}).get("id")]
                DELETES[0] += 1
                self.send({"id": req["id"], "ok": True, "data": {"export_error": "Export folder is read-only."} if DELETES[0] == 1 else {}})
                continue
            if cmd == "record.keep_together":   # #112: only the boundary just offered
                gen = req.get("args", {}).get("gen")
                log(f"payload record.keep_together gen={gen}")
                if not state.get("split") or state["split"].get("gen") != gen:
                    self.send({"id": req["id"], "ok": False, "error": "There is no meeting split to undo now."})
                    continue
                state["split"] = None
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "state", **state})
                continue
            if cmd == "record.keep":
                gen = req.get("args", {}).get("gen")
                if not state.get("stopping") or state["stopping"].get("gen") != gen:
                    self.send({"id": req["id"], "ok": False, "error": "no such countdown"})
                    continue
                if state["stopping"].get("reason") == "call_end":   # as the daemon: only a call-end Keep releases the notes from the call
                    state["for_call"] = False
                state["stopping"] = None
                if state["autoshots"].get("paused") == "countdown":
                    state["autoshots"]["paused"] = None
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "state", **state})
                continue
            if cmd == "record.start" and iv and not (state["consent"] or req.get("args", {}).get("consent")):
                self.send({"id": req["id"], "ok": False, "error": "consent_required: Tell the candidate this interview is being recorded and transcribed, and screenshots may be captured."})
                continue
            if cmd == "record.start":
                state.update(recording=True, since=int(time.time() * 1000), meeting="m-%d" % next(MEETINGS), stopping=None, inactivity_chip=None, handoff=None, handoff_pending=False)
                if bar:
                    state.update(paused=False, paused_ms=0, paused_at=0)
                if iv:
                    state["consent"] = True
                cast({"event": "state", **state})   # after consent, so the cast carries it
                if iv:
                    threading.Thread(target=self.stream_iv_call, daemon=True).start()
            elif cmd == "record.stop":
                state.update(recording=False, stopping=None, inactivity_chip=None)
                if bar:
                    state.update(paused=False, paused_ms=0, paused_at=0, cloud=False)
                cast({"event": "state", **state})
            elif cmd in ("screenshot.capture", "capture.clear", "chat.send"):   # a screenshot waits for the next question
                state["capture"] = cmd == "screenshot.capture"
                self.send({"event": "state", **state})
            if series_suggest and cmd in ("series.suggest", "series.accept", "meetings.set_series"):
                a = req.get("args", {})
                log("payload " + cmd + " " + json.dumps(a, sort_keys=True))
                m = str(a.get("meeting"))
                row = SERIES.setdefault(m, {"series": None, "suggestion": None})
                if cmd == "series.accept":
                    offer = row["suggestion"] or {}
                    target = offer.get("existing") or {"id": "s-new", "name": a.get("name") or offer.get("name")}
                    row.update(series=target, suggestion=None, left=offer)
                    data = {"series": target["id"], "added": 1 + (offer.get("earlier", 0) if a.get("backfill") else 0)}
                elif cmd == "meetings.set_series":
                    row.update(series=None, suggestion=row.pop("left", None))
                    data = {"series": None, "added": 1}
                else:
                    data = {"series": row["series"], "suggestion": row["suggestion"]}
                reply = {"id": req["id"], "ok": True, "data": data}
                if cmd == "series.suggest" and m == "1":   # late: a reply for a meeting no longer selected must be dropped
                    threading.Timer(0.6, self.send, args=(reply,)).start()
                else:
                    self.send(reply)
                continue
            if cmd == "session.restore":   # which meeting, so a recipe run's order can be checked (#129)
                log("restore id=" + str(req.get("args", {}).get("id")))
                if str(req.get("args", {}).get("id")) == "refused":
                    self.send({"id": req["id"], "ok": False, "error": "Stop recording first."})
                    continue
            if cmd == "test.recipes_recording":   # the "/" picker lists Catch me up only while recording
                state["recording"] = bool(req.get("args", {}).get("on"))
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "state", **state})
                continue
            if cmd.startswith("recipes.") or cmd == "test.recipes_reconnect":
                a = req.get("args", {})
                log(f"recipe {cmd[8:]} " + json.dumps(a, sort_keys=True))
                found = next((r for r in RECIPES if r["id"] == a.get("id")), None)
                changed = cmd in ("recipes.save", "recipes.delete", "recipes.reset")
                data = {}
                if cmd == "recipes.list":
                    data = RECIPES
                elif cmd == "test.recipes_reconnect":   # a recipe added while this client was away: it must load on reconnect
                    RECIPE_IDS[0] += 1
                    RECIPES.append({"id": RECIPE_IDS[0], "name": "Added elsewhere", "prompt": "p", "builtin": None})
                    self.send({"id": req["id"], "ok": True, "data": {}})
                    self.request.shutdown(socket.SHUT_RDWR)
                    continue
                elif cmd == "recipes.save" and a.get("id") is None:
                    RECIPE_IDS[0] += 1
                    RECIPES.append({"id": RECIPE_IDS[0], "name": str(a.get("name", "")).strip(), "prompt": str(a.get("prompt", "")).strip(), "builtin": None})
                    data = {"id": RECIPE_IDS[0]}
                elif cmd == "recipes.reset":
                    for i, shipped in enumerate(SHIPPED_RECIPES):
                        RECIPES[:] = [r for r in RECIPES if r.get("builtin") != shipped["builtin"]]
                        RECIPES.insert(i, dict(shipped))
                elif found is None:
                    self.send({"id": req["id"], "ok": False, "error": "That recipe no longer exists."})
                    continue
                elif cmd == "recipes.save":
                    found.update(name=str(a.get("name", "")).strip(), prompt=str(a.get("prompt", "")).strip())
                    data = {"id": found["id"]}
                elif cmd == "recipes.delete":
                    RECIPES.remove(found)
                else:   # recipes.run: the meeting the Library restored must still be the session's
                    if a.get("meeting") == "cancel":   # cancelled before it started: ok, no turn, no answer
                        self.send({"id": req["id"], "ok": True, "data": {"turn": None, "cancelled": True}})
                        continue
                    if a.get("meeting") is not None and str(a.get("meeting")) != str(state.get("meeting") or "1"):
                        self.send({"id": req["id"], "ok": False, "error": "The meeting changed; ask again."})
                        continue
                    data = {"turn": 1}
                self.send({"id": req["id"], "ok": True, "data": data})
                if cmd == "recipes.run":   # answered like an ask; the question is the recipe's prompt, as the daemon's
                    threading.Thread(target=self.typed, args=(found["prompt"],), daemon=True).start()
                if changed:
                    cast({"event": "recipes.changed"})
                continue
            if cmd.startswith("notes.typed."):
                a = req.get("args", {})
                log(f"typed {cmd[12:]} " + " ".join(f"{k}={a[k]}" for k in ("meeting", "id", "text") if k in a))
                note = next((n for n in TYPED if n["id"] == a.get("id")), None)
                if len(str(a.get("text", ""))) > 500:
                    self.send({"id": req["id"], "ok": False, "error": "A note can be at most 500 characters."})
                    continue
                if cmd == "notes.typed.add":
                    m = str(a.get("meeting") or state.get("meeting") or "1")
                    TYPED_IDS[0] += 1
                    note = {"id": TYPED_IDS[0], "meeting": m, "t": None if a.get("meeting") else 42.0, "text": str(a.get("text", "")).strip()}
                    TYPED.append(note)
                    data = {"id": note["id"], "t": note["t"]}
                elif note is None:
                    self.send({"id": req["id"], "ok": False, "error": "That note no longer exists."})
                    continue
                elif cmd == "notes.typed.edit":
                    note["text"] = str(a.get("text", "")).strip()
                    data = {}
                else:
                    TYPED.remove(note)
                    data = {}
                TYPED_STALE.add(note["meeting"])
                self.send({"id": req["id"], "ok": True, "data": data})
                cast({"event": "notes.typed.changed", "meeting": note["meeting"]})
                continue
            data = state if cmd == "state.get" else settings if cmd == "settings.get" else DATA.get(cmd, {})
            if slow and cmd == "settings.get":
                threading.Timer(2.5, self.send, args=({"id": req["id"], "ok": True, "data": settings},)).start()
                continue
            if cmd == "models.list":   # the reply carries the provider it answers, so a client can drop a stale one
                p = req.get("args", {}).get("provider")
                models = MODELS.get(p, "unknown provider")
                reply = {"id": req["id"], "provider": p, **({"ok": True, "data": models} if isinstance(models, list) else {"ok": False, "error": models})}
                if providers and p == "claude-sub":   # slow and out of order: a client that already moved on must drop it
                    threading.Timer(1.0, self.send, args=(reply,)).start()
                else:
                    self.send(reply)
                continue
            if grounded and cmd == "meetings.ask":   # #132: one notes source and one line in the other meeting
                log("payload meetings.ask " + json.dumps(req.get("args", {}), sort_keys=True))
                if ASK["error"]:
                    ASK["error"] = False
                    reply = {"id": req["id"], "ok": False, "error": "The provider did not answer in time"}
                else:
                    reply = {"id": req["id"], "ok": True, "data": {
                        "answer": "The migration moved to Tuesday [M1] and Dana agreed [M2.1].", "searched": 2, "provider": "claude-sub", "cloud": True,
                        "sources": [{"kind": "notes", "meeting": "m2", "title": "Other meeting", "started_at": "2026-10-29 09:00:00"},
                                    {"kind": "line", "meeting": "m1", "title": "Fake standup", "started_at": "2026-10-30 09:00:00", "id": "old-1", "t0": 61.0, "speaker": "Speaker 2", "snippet": "Old migration detail"}]}}
                threading.Timer(1.2 if ASK["slow"] else 0.3, self.send, args=(reply,)).start()
                continue
            if grounded and cmd == "series.suggest" and ASK["series"]:
                self.send({"id": req["id"], "ok": True, "data": {"series": {"id": "s9", "name": "Platform standup"}, "suggestion": None}})
                continue
            if grounded and cmd == "transcript.get":
                args = req.get("args", {})
                around = args.get("around")
                rows = [r for r in GROUND_ROWS if r["meeting"] == "m1"]
                if around:
                    rows = rows if any(r["id"] == around for r in rows) else []
                else:
                    rows = [r for r in rows if r["line"] > (args.get("after_line") or 0) and r["line"] >= 2]
                data = {"meeting": "m1", "lines": [{**r, "speaker": "Alex" if RENAMED[0] and r["speaker_key"] == "1" else r["speaker"]} for r in rows]}
            elif grounded and cmd == "transcript.search":
                args = req.get("args", {})
                q = str(args.get("query", "")).strip().lower()
                data = [{**r, "title": "Fake standup" if r["meeting"] == "m1" else "Other meeting", "started_at": "2026-10-30 09:00:00" if r["meeting"] == "m1" else "2026-10-29 09:00:00"} for r in GROUND_ROWS if len(q) >= 2 and q in r["text"].lower() and (not args.get("meeting") or args["meeting"] == r["meeting"])][:min(max(int(args.get("limit") or 20), 1), 50)]
            elif grounded and cmd == "now.get":
                data = dict(GROUND_NOW)
            elif grounded and cmd == "notes.get":
                data = {"text": "## Summary\nfake", "stale": RENAMED[0]}
            elif lines_mode and cmd == "transcript.get":
                args = req.get("args", {})
                around = args.get("around")
                m = str(args.get("meeting") or state.get("meeting") or "m1")
                if around:
                    hit = next((r for r in LINE_ROWS if r["id"] == around), None)
                    m = hit["meeting"] if hit else m
                    rows = [r for r in LINE_ROWS if r["meeting"] == m] if hit else []
                else:
                    rows = [r for r in LINE_ROWS if r["meeting"] == m and r["line"] > (args.get("after_line") or 0)]
                data = {"meeting": m, "lines": [{k: v for k, v in r.items() if k not in ("meeting", "shortened")} for r in rows]}
            elif lines_mode and cmd == "bookmarks.list":
                m = str(req.get("args", {}).get("meeting") or state.get("meeting") or "1")
                data = [{"line": r["id"], "who": r["who"], "speaker": r["speaker"], "speaker_key": r["speaker_key"], "text": r["text"], "t0": r["t0"]} for r in LINE_ROWS if r["meeting"] == m and r.get("bookmarked")]
            elif lines_mode and cmd == "notes.get":
                data = dict(LINE_NOTES)
            elif lines_mode and cmd == "items.list":
                m = str(req.get("args", {}).get("meeting") or state.get("meeting") or "1")
                data = [dict(i) for i in LINE_ITEMS if i["meeting_id"] == m]
            elif library and cmd == "items.list":
                data = [dict(i) for i in LIB_ITEMS if str(i["meeting_id"]) == str(req.get("args", {}).get("meeting"))]
            elif library and cmd == "notes.get":
                data = {"text": LIB_NOTES.get(str(req.get("args", {}).get("meeting")), ""), "stale": False}
            elif drop and cmd == "transcript.get":
                data = {"meeting": "m1", "lines": [l for l in SPOKEN if l["line"] > req.get("args", {}).get("after_line", 0)]}
            elif voice_mode and cmd == "transcript.get":
                data = {"meeting": "m1", "lines": [{"line": 1, "id": "room-1", "who": "room", "speaker": "", "speaker_key": "", "text": "Earlier room remark", "t0": 1.0, "t1": 2.5}] if req.get("args", {}).get("after_line", 0) == 0 else []}
            elif reask and cmd == "now.get":
                data = {"status": "writing", "question": "old?", "answer": "OLD1", "turn": 1, "cite_max": 0, "cite_notes": 0, "sources": [], "provider": PROVIDER["provider"], "model": PROVIDER["model"], "suggestions": []}
            elif drop and cmd == "now.get":
                data = {"status": "writing" if ANSWER["streaming"] else "ready" if ANSWER["body"] else "idle", "question": ANSWER["question"], "answer": ANSWER["body"], "turn": 1, "cite_max": 0, "cite_notes": 0, "sources": [], "provider": PROVIDER["provider"], "model": PROVIDER["model"], "suggestions": ANSWER["suggestions"]}
            if cmd == "notes.get" and isinstance(data, dict):
                m = str(req.get("args", {}).get("meeting"))
                data = {**data, "typed": [{k: n[k] for k in ("id", "t", "text")} for n in TYPED if n["meeting"] == m]}
                if m in TYPED_STALE:
                    data["stale"] = True
            if discard and cmd == "notes.get":
                m = str(req.get("args", {}).get("meeting"))
                log("payload notes.get meeting=" + m)
                data = {**(data if isinstance(data, dict) else {"text": data}), "discardable": m in ("3", "10", "99")}
            if library and cmd == "notes.get":   # the data is chosen above; only its arrival is late
                threading.Timer(0.8, self.send, args=({"id": req["id"], "ok": True, "data": data},)).start()
                continue
            if library and cmd == "notes.bump":
                LIB_NOTES["1"] = "# Meeting recap\nupdated"
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "notes.updated", "meeting": 1})
                continue
            if cmd == "voice.status":
                self.send({"id": req["id"], "ok": True, "data": voice_status()})
                continue
            if cmd == "voice.enroll":
                if state["recording"]:
                    self.send({"id": req["id"], "ok": False, "error": "Stop recording before enrolling your voice."})
                else:
                    VOICE.update(enrolled=True, model="3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx", created=1761700000000)
                    threading.Timer(0.3, self.send, args=({"id": req["id"], "ok": True, "data": voice_status()},)).start()
                continue
            if cmd == "voice.delete":
                VOICE.update(enrolled=False, model="", created=0)
                self.send({"id": req["id"], "ok": True, "data": {}})
                continue
            if discard and cmd == "session.discard":   # 10 is deleted; 3 and 99 have a tracked export; the rest are not discardable
                args = req.get("args", {})
                m = str(args.get("id"))
                if args.get("exports"):   # confirmed in the export dialog: the intent is kept
                    log("payload session.discard id=" + m + " exports=" + str(args["exports"]) + " token=" + str(args.get("token", "")))
                    self.send({"id": req["id"], "ok": True, "data": {"deleted": True, "path": "/tmp/meeting-preview"}})
                    continue
                log("payload session.discard id=" + m)
                response = {"ok": True, "data": {}} if m == "10" else {"ok": False, "error": "needs_confirmation: This meeting has an exported file."} if m in ("3", "99") else {"ok": False, "error": "not_discardable: Not a discardable meeting."}
                self.send({"id": req["id"], **response})
                continue
            if discard and cmd == "session.delete.preview":
                self.send({"id": req["id"], "ok": True, "data": {"path": "/tmp/meeting-preview", "token": "meeting-version"}})
                continue
            if delete_export and cmd in ("session.delete.preview", "session.delete"):
                args = req.get("args", {})
                if cmd == "session.delete.preview":
                    response = {"ok": True, "data": {"path": "/tmp/meeting-preview", "token": "meeting-version"}}
                elif args.get("token"):
                    response = {"ok": False, "error": "database-only choice unexpectedly sent a token"}
                else:
                    response = {"ok": True, "data": {}}
                self.send({"id": req["id"], **response})
                continue
            if iv and cmd.startswith(("candidate", "questions.")):
                ok, data, announce = iv_cmd(cmd, req.get("args", {}))
                self.send({"id": req["id"], "ok": ok, **({"data": data} if ok else {"error": data})})
                if announce:
                    self.send({"event": "questions.updated", "candidate": announce})
                continue
            if iv and cmd == "session.new":
                state["candidate"] = req.get("args", {}).get("candidate")
                self.send({"id": req["id"], "ok": True, "data": {}})
                self.send({"event": "state", **state})
                continue
            if cmd == "meetings.speaker_stats":
                m = str(req.get("args", {}).get("meeting", ""))
                log(f"speaker_stats {time.monotonic():.3f} {m}")
                if m in ("2", "m2"):
                    stats = [
                        {"label": "You", "speaker_key": "me", "seconds": 95.0, "turns": 4},
                        {"label": "Alex", "speaker_key": "0", "seconds": 62.0, "turns": 3},
                    ]
                else:
                    stats = [
                        {"label": "Sam", "speaker_key": "0", "seconds": 140.0, "turns": 5},
                    ]
                self.send({"id": req["id"], "ok": True, "data": stats})
                continue
            if cmd.startswith(("profiles.", "prompts.")):
                if cmd in ("profiles.folder", "profiles.set_watch_rules"):
                    log("payload " + cmd + " " + json.dumps(req.get("args", {}), sort_keys=True))
                ok, data = profiles_cmd(cmd, req.get("args", {}))
                self.send({"id": req["id"], "ok": ok, **({"data": data} if ok else {"error": data})})
                continue
            if cmd in ("presets.list", "providers.list", "providers.add", "providers.update", "providers.remove", "providers.test"):
                ok, data, changed, evs = providers_cmd(cmd, req.get("args", {}))
                self.send({"id": req["id"], "ok": ok, **({"data": data} if ok else {"error": data})})
                for ev in evs:
                    cast(ev)
                if changed:
                    cast({"event": "providers.changed"})
                continue
            if cmd == "settings.set":
                k, val = req["args"]["key"], req["args"].get("value")
                if k == "voice_commands" and val is True:
                    if settings.get("voice_check_paused"):
                        self.send({"id": req["id"], "ok": False, "error": "Resume the voice check before turning on voice commands."})
                        continue
                    if not VOICE["enrolled"]:
                        self.send({"id": req["id"], "ok": False, "error": "Enroll your voice before turning on voice commands."})
                        continue
                if k in ("chat_provider", "live_provider", "speech_provider") and isinstance(val, str) and val.startswith("custom-"):
                    want_kind = "speech" if k == "speech_provider" else "chat"
                    if not any(c["id"] == val and c["kind"] == want_kind for c in CUSTOM_PROVIDERS):
                        self.send({"id": req["id"], "ok": False, "error": "This provider no longer exists."})
                        continue
            if cmd == "meetings.export":
                m = str(req.get("args", {}).get("meeting", "1"))
                folder = (settings.get("export_folder") or "").strip()
                if not folder:
                    self.send({"id": req["id"], "ok": False, "error": "Choose an export folder first."})
                    continue
                if folder.endswith("/fail"):
                    self.send({"id": req["id"], "ok": False, "error": "Could not export the meeting: permission denied"})
                    continue
                p = os.path.join(folder, "2026-10-30 Fake standup")
                self.send({"id": req["id"], "ok": True, "data": {"path": p}})
                self.send({"event": "export.done", "meeting": m, "path": p})
                continue
            if cmd == "settings.search":
                q = (req.get("args", {}).get("query") or "").strip().lower()
                data = [r for r in DATA["settings.search"] if not q or q in r["key"] or q in r["label"].lower()]
            if grounded and cmd == "speakers.rename":
                args = req.get("args", {})
                if args.get("key") != "1":
                    self.send({"id": req["id"], "ok": False, "error": "Unknown speaker"})
                    continue
                RENAMED[0] = True
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "speakers.renamed", "meeting": "m1", "key": "1", "name": args.get("name", "").strip()})
                continue
            if lines_mode and cmd == "transcript.edit":
                args = req.get("args", {})
                lid = str(args.get("id") or "")
                txt = str(args.get("text") or "").strip()
                row = next((r for r in LINE_ROWS if r["id"] == lid), None)
                if not txt:
                    self.send({"id": req["id"], "ok": False, "error": "A line cannot be empty."})
                    continue
                if row is None:
                    self.send({"id": req["id"], "ok": False, "error": "That line no longer exists."})
                    continue
                heard = row.get("heard") or row["text"]
                row["text"] = txt
                row["edited"] = True
                if txt == heard:
                    row.pop("heard", None)
                    heard_out = None
                else:
                    row["heard"] = heard
                    heard_out = heard
                LINE_NOTES["stale"] = True
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "transcript.edited", "id": lid, "text": txt, "edited": True, "heard": heard_out})
                continue
            if lines_mode and cmd == "bookmark.set":
                args = req.get("args", {})
                lid = str(args.get("line") or "")
                on = bool(args.get("on"))
                row = next((r for r in LINE_ROWS if r["id"] == lid), None)
                if row is None:
                    self.send({"id": req["id"], "ok": False, "error": "That line no longer exists."})
                    continue
                row["bookmarked"] = on
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "transcript.bookmarked", "id": lid, "on": on})
                continue
            if lines_mode and cmd in ("notes.edit", "notes.restore"):   # #151: the owner's edit, in memory
                a = req.get("args", {})
                log(f"payload {cmd} " + json.dumps(a, sort_keys=True))
                if cmd == "notes.edit":
                    if not LINE_NOTES.get("edited"):
                        LINE_NOTES["generated"] = LINE_NOTES["text"]
                    LINE_NOTES.update(text=a.get("text", ""), edited=True, can_restore_generated=True, can_undo=False)
                elif a.get("to") == "edit":
                    LINE_NOTES.update(generated=LINE_NOTES["text"], text=LINE_NOTES.pop("replaced", ""), edited=True, can_restore_generated=True, can_undo=False)
                else:
                    LINE_NOTES.update(text=LINE_NOTES.get("generated", ""), edited=False, can_restore_generated=False)
                self.send({"id": req["id"], "ok": True, "data": {}})
                cast({"event": "notes.updated", "meeting": a.get("meeting"), "status": "ready"})
                continue
            if lines_mode and cmd == "notes.regenerate":
                m = req.get("args", {}).get("meeting", "1")
                log("payload notes.regenerate " + json.dumps(req.get("args", {}), sort_keys=True))
                if LINE_NOTES.get("edited"):
                    if not req.get("args", {}).get("replace_edits"):
                        self.send({"id": req["id"], "ok": False, "error": "edited_notes: The notes were edited"})
                        continue
                    LINE_NOTES.update(replaced=LINE_NOTES["text"], edited=False, can_restore_generated=False, can_undo=True,
                                      text="## Summary\nRegenerated over the edit")
                    self.send({"id": req["id"], "ok": True, "data": {}})
                    cast({"event": "notes.updated", "meeting": m})
                    continue
                self.send({"id": req["id"], "ok": True, "data": {}})
                if LINE_NOTES["status"] == "ready":
                    LINE_NOTES.update(status="pending")
                    cast({"event": "notes.attempt_started", "meeting": m})
                    continue
                LINE_NOTES.update(text="## Summary\nRegenerated notes", stale=False, status="ready", error=None)
                TYPED_STALE.discard(str(m))
                cast({"event": "notes.updated", "meeting": m})
                continue
            if lines_mode and cmd == "test.recap_interrupted":
                LINE_NOTES.update(status="interrupted", error=None, capture_interrupted=True)
                cast({"event": "notes.updated", "meeting": req.get("args", {}).get("meeting", "1")})
            if lines_mode and cmd in ("meetings.retranscribe", "audio.delete", "test.audio", "test.retranscribe_done", "test.audio_chip"):   # #131
                a = req.get("args", {})
                m = a.get("meeting", "3")
                log(f"payload {cmd} " + json.dumps(a, sort_keys=True))
                self.send({"id": req["id"], "ok": True, "data": {"total": 2} if cmd == "meetings.retranscribe" else {}})
                if cmd == "meetings.retranscribe":
                    cast({"event": "retranscribe.progress", "meeting": m, "done": 1, "total": 2})
                elif cmd == "test.retranscribe_done":
                    cast({"event": "retranscribe.done", "meeting": m, "notice": "Transcribed again; the notes could not be regenerated"})
                elif cmd == "test.audio_chip":
                    state.update(recording=bool(a.get("on")), audio_kept=bool(a.get("on")))
                    cast({"event": "state", **state})
                else:
                    LINE_NOTES["audio"] = a.get("audio", {"kept": False})
                    LINE_NOTES["split"] = bool(a.get("split"))
                    cast({"event": "notes.updated", "meeting": m})
                continue
            if lines_mode and cmd == "test.recap_ready":   # a fresh recap: nothing stale, no Retry
                m = req.get("args", {}).get("meeting", "1")
                LINE_NOTES.update(status="ready", stale=False, error=None, capture_interrupted=False)
                TYPED_STALE.discard(str(m))
                cast({"event": "notes.updated", "meeting": m})
            if lines_mode and cmd == "test.recap_failed":
                m = req.get("args", {}).get("meeting", "1")
                self.send({"id": req["id"], "ok": True, "data": {}})
                LINE_NOTES.update(status="failed", error="The provider returned HTTP 503.")
                cast({"event": "notes.updated", "meeting": m})
                continue
            self.send({"id": req["id"], "ok": True, "data": data})
            if cmd == "test.next":
                NEXT_TURN.set()
            if cmd == "settings.set":
                settings[req["args"]["key"]] = req["args"]["value"]
                for r in DATA["settings.search"]:
                    if r["key"] == req["args"]["key"]:
                        r["value"] = req["args"]["value"]
                self.send({"event": "settings", "settings": settings})
            elif cmd == "session.restore" and grounded:   # reply first, then reset, replayed lines, state: the real daemon's order
                m = str(req["args"].get("id", ""))
                state["meeting"] = m
                self.send({"event": "session.reset"})
                for r in GROUND_ROWS:
                    if r["meeting"] == m:
                        self.send({"event": "transcript.final", **{k: v for k, v in r.items() if k not in ("line", "meeting")}})
                self.send({"event": "state", **state})
            elif cmd == "session.restore" and lines_mode:
                m = str(req["args"].get("id", ""))
                self.send({"event": "session.reset"})
                self.send({"event": "history", "rows": [
                    {"who": "question", "text": "What was the rollout plan?"},
                    {"who": "answer", "text": "See the rollout window [1].", "sources": LINE_SAVED_SOURCES, "cite_max": 1, "cite_notes": 0},
                ]})
                if m != "2":
                    state["meeting"] = m
                    for r in LINE_ROWS:
                        if r["meeting"] == m:
                            self.send({"event": "transcript.final", **{k: v for k, v in r.items() if k not in ("line", "meeting", "shortened")}})
                    self.send({"event": "state", **state})
            elif cmd == "session.restore":
                self.send({"event": "session.reset"})
                self.send({"event": "history", "rows": [{"who": "question", "text": "old q"}, {"who": "answer", "text": "old a"}]})
            if cmd == "chat.send":
                threading.Thread(target=self.reask_tail if reask else self.typed, args=(req["args"].get("text", ""),) if reask else (req["args"].get("text", ""), req["args"].get("line")), daemon=True).start()
            if cmd == "state.get" and not bar:   # --bar plays no transcript or answer: the harness drives the events
                if discard:
                    threading.Thread(target=self.stream_discard, daemon=True).start()
                threading.Thread(target=self.stream_desktop if desktop else self.stream_grounded if grounded else self.stream_lines if lines_mode else self.stream_stale if stale else self.stream_resume if reask else self.stream_voice if voice_mode else self.stream_resume if drop and dropped[0] else self.stream_live if live else self.stream, daemon=True).start()


class Server(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True


os.makedirs(os.path.dirname(sock_path), mode=0o700, exist_ok=True)
if call:
    now_ms = int(time.time() * 1000)
    with open(os.path.join(os.path.dirname(os.path.dirname(sock_path)), "meeting-mode.json"), "w") as f:
        json.dump({"active": True, "reason": "Zoom", "since": now_ms - 90_000, "updated": now_ms, "pid": os.getpid(), "call": "call", "callApp": "Zoom",
                   "callTitle": "Weekly sync", "callSince": now_ms - 90_000, "callDetected": True}, f)
if os.path.exists(sock_path):
    os.unlink(sock_path)
Server(sock_path, Handler).serve_forever()
