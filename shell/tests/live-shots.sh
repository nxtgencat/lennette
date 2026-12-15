#!/usr/bin/env bash
# Frames of a live meeting against fake-daemon.py --live: partial words, a
# question from the other side, a streamed answer, then suggestions.
# usage: [SCENARIO=live|k8s|team|team-minor|interviewer|r5|first-run|no-daemon|error|providers|call|stopping|inactivity|window-states] [SCALE=100] [MEETINGAI_GEOMETRY=1] live-shots.sh [OUT_DIR]   (needs a Wayland session and grim)
# SCENARIO=k8s plays the captured real answer (fake-daemon.py --k8s); SCALE is the text_scale setting.
# MEETINGAI_GEOMETRY=1 also runs tests/check-geometry.py on what the harness dumped. SCENARIO=providers switches through every
# provider and asserts the model dropdowns (fake-daemon.py --providers). QML warnings (stdout or stderr) fail the run. SCENARIO=team-minor is team with every action minor.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-/tmp/meetingai-live}
scenario=${SCENARIO:-live}; export SCENARIO=$scenario; [ "$scenario" = error ] && export MEETINGAI_ASK=1; scale=${SCALE:-100}; size=${CARD_SIZE:-}   # SCENARIO=r5 CARD_SIZE=700x520 (not SIZE: the Nix toolchain exports SIZE=size): resized card, Profiles and Prompts tabs
tree=${OMARCHY_SHELL_TREE:-/nix/store/gmshfnfmc8wrz4f85f49b3xx1j8a6v0l-nixarchy-omarchy-tree/shell}
work=$(mktemp -d /tmp/nm.XXXX)   # short: unix socket paths cap at 108 bytes
trap 'kill $(jobs -p) 2>/dev/null || true; chmod -R u+w "$work"; rm -rf "$work"' EXIT
mkdir -p "$out" "$work/cfg"
# THEME=flexoki-light (any name under the omarchy themes dir): run with that theme instead of the current one
if [ -n "${THEME:-}" ]; then
    mkdir -p "$work/home/.local/state/omarchy/current"
    ln -s "$(dirname "$tree")/themes/$THEME" "$work/home/.local/state/omarchy/current/theme"
fi
cp -rs "$tree"/* "$work/cfg/"
rm -f "$work/cfg/shell.qml"
for f in "$here"/*.qml; do ln -s "$f" "$work/cfg/$(basename "$f")"; done
ln -s "$here/tests/geometry.js" "$work/cfg/geometry.js"
ln -s "$here/tests/harness-$(case $scenario in r5) echo r5 ;; providers) echo providers ;; *) echo live ;; esac).qml" "$work/cfg/shell.qml"
real_run=$XDG_RUNTIME_DIR
. "$(dirname "$0")/headless.sh"
export XDG_RUNTIME_DIR="$work/run"
mkdir -m 700 "$XDG_RUNTIME_DIR"
if [ "$scenario" != no-daemon ]; then   # no-daemon: nothing listens, to see the Setup card
    python3 "$here/tests/fake-daemon.py" "$XDG_RUNTIME_DIR/nixarchy-meetingai/daemon.sock" "$work/fake.log" $([ "$scenario" = r5 ] || echo --$scenario) --scale=$scale ${size:+--size=$size} &
fi
sleep 0.5
env ${THEME:+HOME="$work/home"} timeout 30 quickshell -p "$work/cfg" 2> "$work/qs.err" | tee "$work/qs.out" | grep -av "GEO {" &   # quickshell logs (console.log too) to stdout
qs=$!
# Capture only the overlay card (it is centred on its full-screen layer on the
# focused monitor): full-desktop frames would include whatever else is open.
geom() {
    local sig layer
    if [ "$HEADLESS" = 1 ]; then layer="0 0 1920 1080"; echo "$layer" > "$work/layer"; else
    sig=$(ls -t "$real_run"/hypr | head -1)
    layer=$(XDG_RUNTIME_DIR="$real_run" HYPRLAND_INSTANCE_SIGNATURE=$sig hyprctl -j layers | python3 -c '
import json, sys
for mon in json.load(sys.stdin).values():
    for lv in mon["levels"].values():
        for l in lv:
            if l["namespace"] == "nixarchy-meetingai":
                print(l["x"], l["y"], l["w"], l["h"])')
    echo "$layer" > "$work/layer"
    fi
    python3 -c '
import sys
x, y, w, h = map(float, sys.argv[1:5])
cw, ch = min(w - 80, 900), min(h - 80, 760)   # Overlay.qml default card size
if len(sys.argv) > 5 and "x" in sys.argv[5]:
    cw, ch = map(float, sys.argv[5].split("x"))
print("%d,%d %dx%d" % (x + (w - cw) / 2, y + (h - ch) / 2, cw, ch))' $layer $size
}
sleep 3.4; g=$(geom)
# compact (#138): on Hyprland the layer is the card itself; headless reports the whole output, so take its top-right quarter
if [ "$scenario" = compact ]; then
    read -r lx ly lw lh < "$work/layer"
    if [ "$HEADLESS" = 1 ]; then g="$((${lx%.*} + ${lw%.*} / 2)),${ly%.*} $((${lw%.*} / 2))x$((${lh%.*} / 2))"; else g="${lx%.*},${ly%.*} ${lw%.*}x${lh%.*}"; fi
fi
# name:seconds to wait before the crop (the harness opens Settings at 16 s)
case $scenario in
    r5) frames="1-resized:1 2-profiles:4.5 3-prompts:4" ;;
    first-run) frames="1-setup:0.5" ;;
    no-daemon) frames="1-no-daemon:0.5" ;;
    error) frames="1-waiting:11.2 2-failed:4" ;;
    team|team-minor) frames="1-items:3 1b-items-open:2.2 2-last-time:3.8 3-settings:4" ;;
    interviewer) frames="1-consent:0.1 2-bank:5.5 3-candidate:9.5 4-new:2 5-attach:2 6-delete:2" ;;   # banner at ~3.5 s, bank after consent at 6 s, Candidate tab after 16 s
    providers) frames="1-opencode-error:5.1 2-providers-tab:5.5" ;;   # opencode's list fails at ~8 s; the Providers tab opens at 13 s
    compact) frames="1-question:1 2-answering:2.4 3-ready:3" ;;   # before the harness opens Settings at 16 s
    k8s) frames="1-answering:2 2-ready:9 3-settings:4 4-mode:2" ;;
    call) frames="1-chip:0.3 2-maybe:0.6 3-recording:0.6" ;;   # a Zoom call (outlined dot + chip), then a maybe (dim dot), then recording (filled dot + timer)
    stopping) frames="1-overlay:0.5 2-bar:0.3" ;;
    inactivity) frames="1-overlay:0.5 2-bar:0.3" ;;
    window-states) frames="1-bound:0.5 2-ambiguous:0.5 3-none:0.5" ;;
    voice-command) frames="1-voice-command:0.2" ;;
    watch-alert) frames="1-watch-alert:0.2" ;;
    speakers) frames="1-speakers-live:8.5 2-speakers-past:1.6" ;;
    show-prompt) frames="1-show-prompt:0.2" ;;
    fallback-toast) frames="1-fallback-toast:0.2" ;;
    *) frames="1-question:1 2-answering:2.4 3-suggestions:3 4-you-speaking:2.2 5-asked:2.4 6-settings:4 7-mode:2 8-bar:0.3" ;;
esac
for f in $frames; do
    sleep "${f#*:}"
    region=$g
    case ${f%:*} in *-bar) read -r lx ly _ < "$work/layer"; region="$lx,$ly $(case $scenario in stopping|inactivity) echo 320 ;; *) echo 160 ;; esac)x36" ;; esac   # the bar widget pill, top left of the monitor
    case ${f%:*} in 1-chip|2-maybe|3-recording) read -r lx ly _ < "$work/layer"; region="$lx,$ly 320x36" ;; esac
    if [ "$scenario" = call ]; then   # the next state for the bar: maybe, then the recording (the fake daemon answers record.start)
        case ${f%:*} in
            2-maybe) python3 -c 'import sys; p = sys.argv[1]; s = open(p).read(); open(p, "w").write(s.replace("\"call\": \"call\"", "\"call\": \"maybe\""))' "$XDG_RUNTIME_DIR/meeting-mode.json" ;;   # in place: the watcher sees it
            3-recording) python3 -c 'import socket,json,os,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(b"{\"id\":1,\"cmd\":\"record.start\",\"args\":{},\"origin\":\"shell\"}\n"); s.recv(4096)' "$XDG_RUNTIME_DIR/nixarchy-meetingai/daemon.sock" ;;
        esac
        sleep 0.5
    fi
    if [ "$scenario" = window-states ]; then
        case ${f%:*} in
            2-ambiguous) python3 -c 'import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(b"{\"id\":1,\"cmd\":\"test.window\",\"args\":{\"state\":\"ambiguous\",\"class\":\"\"},\"origin\":\"shell\"}\n"); s.recv(4096)' "$XDG_RUNTIME_DIR/nixarchy-meetingai/daemon.sock"; sleep 0.5 ;;
            3-none) python3 -c 'import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(b"{\"id\":1,\"cmd\":\"test.window\",\"args\":{\"state\":\"none\",\"class\":\"\"},\"origin\":\"shell\"}\n"); s.recv(4096)' "$XDG_RUNTIME_DIR/nixarchy-meetingai/daemon.sock"; sleep 0.5 ;;
        esac
    fi
    if [ "$scenario" = voice-command ]; then
        python3 -c 'import socket,sys,time; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(b"{\"id\":1,\"cmd\":\"test.cast\",\"args\":{\"event\":{\"event\":\"voice.command\",\"kind\":\"decisions\",\"line\":\"l1\",\"meeting\":\"other-meeting\"}},\"origin\":\"shell\"}\n"); s.recv(4096); time.sleep(1.5); s.sendall(b"{\"id\":2,\"cmd\":\"test.cast\",\"args\":{\"event\":{\"event\":\"voice.command\",\"kind\":\"actions\",\"line\":\"l1\",\"meeting\":\"m2\"}},\"origin\":\"shell\"}\n"); s.recv(4096)' "$XDG_RUNTIME_DIR/nixarchy-meetingai/daemon.sock"
        sleep 0.5
    fi
    if [ "$scenario" = watch-alert ]; then
        python3 -c 'import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(b"{\"id\":1,\"cmd\":\"test.cast\",\"args\":{\"event\":{\"event\":\"watch.alert\",\"line\":\"l1\",\"severity\":\"warning\",\"message\":\"Budget mentioned\",\"suggestion\":\"Check Q4 numbers\"}},\"origin\":\"shell\"}\n"); s.recv(4096)' "$XDG_RUNTIME_DIR/nixarchy-meetingai/daemon.sock"
        sleep 0.5
    fi
    if [ "$scenario" = fallback-toast ]; then
        python3 -c 'import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(b"{\"id\":1,\"cmd\":\"test.cast\",\"args\":{\"event\":{\"event\":\"fallback.used\",\"work\":\"recap\",\"provider\":\"openai\",\"model\":\"gpt-4o-mini\",\"failed\":\"anthropic\",\"reason\":\"HTTP 429\"}},\"origin\":\"shell\"}\n"); s.recv(4096)' "$XDG_RUNTIME_DIR/nixarchy-meetingai/daemon.sock"
        sleep 0.5
    fi
    grim -g "$region" "$out/crop-${f%:*}.png"
done
if [ "$scenario" = window-states ]; then sleep 0.4; kill "$qs" 2>/dev/null || true; fi
wait "$qs" || true
# QML problems: an ERROR, a binding loop, a TypeError, a ReferenceError, any file.qml:line (our own GEO/PROV/KEY dumps are not problems)
if grep -aE 'ERROR|\.qml:[0-9]+|Binding loop|TypeError|ReferenceError' "$work/qs.err" "$work/qs.out" | grep -avE 'GEO \{|COMPACT \{|PROV |KEY |MINOR |DROP |STOPPING |INACTIVITY |WIN_STATE |VOICE_CMD_|WATCH_ALERT |WATCH_SAVED |SPEAKERS_|SHOW_PROMPT |FALLBACK_TOAST '; then echo "FAIL: QML problems above" >&2; exit 1; fi
case $scenario in
    stopping)
        python3 - "$work/qs.out" "$work/fake.log" <<'PY'
import json, re, sys
line = next((l for l in open(sys.argv[1], errors="replace") if "STOPPING {" in l), None)
if not line:
    sys.exit("FAIL (stopping): no STOPPING dump")
d = json.loads(line[line.index("STOPPING ") + 9:])
log = open(sys.argv[2]).read()
if not re.match(r"^Notes stop in \d+ s · Keep$", d.get("chip", "")) or d.get("notice") != "Notes stop in 30 s · press to keep" or not d.get("paused") or not d.get("cleared") or "record.keep gen=7" not in log:
    sys.exit(f"FAIL (stopping): {d} log={log!r}")
print("stopping: chip, overlay notice, paused autoshots and record.keep ok")
PY
        ;;
    inactivity)
        python3 - "$work/qs.out" "$work/fake.log" <<'PY'
import json, sys
line = next((l for l in open(sys.argv[1], errors="replace") if "INACTIVITY {" in l), None)
if not line:
    sys.exit("FAIL (inactivity): no INACTIVITY dump")
d = json.loads(line[line.index("INACTIVITY ") + 11:])
log = open(sys.argv[2]).read()
if d.get("chip") != "No sound for 10 min · Stop notes" or d.get("notice") != "No sound for 10 min · press to stop notes" or not d.get("cleared") or "record.stop reason=inactivity_chip" not in log:
    sys.exit(f"FAIL (inactivity): {d} log={log!r}")
print("inactivity: chip, overlay notice and Stop notes action ok")
PY
        ;;
    window-states)
        python3 - "$work/qs.out" <<'PY'
import json, sys
dumps = [json.loads(l[l.index("WIN_STATE ") + 10:]) for l in open(sys.argv[1], errors="replace") if "WIN_STATE {" in l]
views = [d.get("view") for d in dumps]
tips = [d.get("tip", "").split(" · ", 2)[2] if d.get("tip", "").count(" · ") >= 2 else "" for d in dumps]
if views != ["Meeting window · Zoom", "Several possible windows", "No meeting window"] or tips != ["Meeting window · Zoom", "several possible windows", "no meeting window"]:
    sys.exit(f"FAIL (window-states): views={views} tips={tips}")
print("window-states: bound, ambiguous and none in tooltip and meeting view ok")
PY
        ;;
    voice-command)
        python3 - "$work/qs.out" <<'PY'
import json, sys
out = open(sys.argv[1], errors="replace").read().splitlines()
seen = [json.loads(l[l.index("VOICE_CMD_SEEN ") + 15:]) for l in out if "VOICE_CMD_SEEN " in l]
match = next((l for l in out if "VOICE_CMD_MATCH " in l), None)
if not match:
    sys.exit("FAIL (voice-command): no VOICE_CMD_MATCH dump")
dm = json.loads(match[match.index("VOICE_CMD_MATCH ") + 16:])
# the other meeting's event is "decisions": it must never reach the toast or the filter
if any("Decisions" in d["toast"] or d["filter"] == "decision" for d in seen):
    sys.exit(f"FAIL (voice-command): other-meeting event changed UI: {seen}")
if not (dm.get("toast") and "Showing Actions" in dm.get("toastText", "") and dm.get("items") and "Pad the migration by two days" in dm.get("itemsText", "") and "Ship next Tuesday if QA signs off" not in dm.get("itemsText", "")):
    sys.exit(f"FAIL (voice-command): matching event did not filter items or toast: {dm}")
print("voice-command: toast, filtered items, and other-meeting ignore ok")
PY
        ;;
    watch-alert)
        python3 - "$work/qs.out" "$work/fake.log" <<'PY'
import json, sys
line = next((l for l in open(sys.argv[1], errors="replace") if "WATCH_ALERT " in l), None)
log = open(sys.argv[2]).read()
if not line:
    sys.exit("FAIL (watch-alert): no WATCH_ALERT dump")
d = json.loads(line[line.index("WATCH_ALERT ") + 12:])
sent = [json.loads(l.split("payload profiles.set_watch_rules ", 1)[1]) for l in log.splitlines() if "payload profiles.set_watch_rules " in l]
want = {"name": "Backend interview", "rules": [{"words": ["budget"], "severity": "warning", "message": "Budget mentioned", "suggestion": "Check Q4 numbers"}]}
if sent != [want]:
    sys.exit(f"FAIL (watch-alert): saved request {sent} != {want}")
saved = next((l for l in open(sys.argv[1], errors="replace") if "WATCH_SAVED " in l), None)
if not saved or json.loads(saved[saved.index("WATCH_SAVED ") + 12:]).get("saved") != "Saved":
    sys.exit(f"FAIL (watch-alert): the save did not succeed: {saved!r}")
if not (d.get("visible") and "Budget mentioned" in d.get("msg", "") and "Check Q4 numbers" in d.get("sug", "")):
    sys.exit(f"FAIL (watch-alert): banner mismatch: {d}")
print("watch-alert: rule saved and alert banner shown ok")
PY
        ;;
    speakers)
        python3 - "$work/qs.out" "$work/fake.log" <<'PY'
import json, sys
out = open(sys.argv[1], errors="replace").read().splitlines()
live = next((l for l in out if "SPEAKERS_LIVE " in l), None)
past = next((l for l in out if "SPEAKERS_PAST " in l), None)
if not live or not past:
    sys.exit(f"FAIL (speakers): missing dumps live={live!r} past={past!r}")
dl = json.loads(live[live.index("SPEAKERS_LIVE ") + 14:])
dp = json.loads(past[past.index("SPEAKERS_PAST ") + 14:])
reqs = []
for l in open(sys.argv[2]):
    if l.startswith("speaker_stats "):
        _, ts, mid = l.strip().split(None, 2)
        reqs.append((float(ts), mid))
live_reqs = [t for t, m in reqs if m == "2"]
past_reqs = [t for t, m in reqs if m == "1"]
gaps = [b - a for a, b in zip(live_reqs, live_reqs[1:])]
if len(live_reqs) < 2 or min(gaps) < 10.0:
    sys.exit(f"FAIL (speakers): live requests must be at least 10 s apart: {live_reqs}")
if len(past_reqs) != 1:
    sys.exit(f"FAIL (speakers): expected 1 past request, got {len(past_reqs)}: {past_reqs}")
if not ("You" in dl.get("text", "") and "1:35" in dl.get("text", "") and "4 turns" in dl.get("text", "")):
    sys.exit(f"FAIL (speakers): live card text missing fields: {dl}")
if not ("Sam" in dp.get("text", "") and "2:20" in dp.get("text", "") and "5 turns" in dp.get("text", "")):
    sys.exit(f"FAIL (speakers): past card text missing fields: {dp}")
print("speakers: >=10s live interval, 1 past request, and rendered cards ok")
PY
        ;;
    show-prompt)
        python3 - "$work/qs.out" <<'PY'
import json, sys
line = next((l for l in open(sys.argv[1], errors="replace") if "SHOW_PROMPT " in l), None)
if not line:
    sys.exit("FAIL (show-prompt): no SHOW_PROMPT dump")
d = json.loads(line[line.index("SHOW_PROMPT ") + 12:])
if not (d.get("visible") and "Preview system prompt (live)" in d.get("text", "") and "Preview user prompt [transcript]" in d.get("text", "")):
    sys.exit(f"FAIL (show-prompt): dialog mismatch: {d}")
print("show-prompt: dialog opened with returned prompt ok")
PY
        ;;
    fallback-toast)
        python3 - "$work/qs.out" <<'PY'
import json, sys
line = next((l for l in open(sys.argv[1], errors="replace") if "FALLBACK_TOAST " in l), None)
if not line:
    sys.exit("FAIL (fallback-toast): no FALLBACK_TOAST dump")
d = json.loads(line[line.index("FALLBACK_TOAST ") + 15:])
if not (d.get("toast") and "Recap" in d.get("text", "") and "gpt-4o-mini" in d.get("text", "") and d.get("before", -1) >= 0 and d.get("after") == d.get("before")):
    sys.exit(f"FAIL (fallback-toast): {d}")
print("fallback-toast: toast shown with no transcript line added ok")
PY
        ;;
esac
case $scenario in team|team-minor)
    python3 - "$work/qs.out" "$scenario" <<'PY'
import json, sys
line = next((l for l in open(sys.argv[1], errors="replace") if "MINOR {" in l), None)
want = "Mentioned (3)" if sys.argv[2] == "team-minor" else "Mentioned (1)"   # fake-daemon.py: one minor action, or all three
if not line:
    sys.exit("FAIL (minor): no MINOR dump")
d = json.loads(line[line.index("MINOR ") + 6:])
if not (d.get("found") and d.get("focused") and d.get("label") == want and d.get("before") is False and d.get("after") is True):
    sys.exit(f"FAIL (minor): {d}")
print(f"minor: {want} is focusable, named, collapsed, and its minor action shows once pressed")
PY
    ;;
esac
if [ "$scenario" = providers ]; then
    python3 - "$work/qs.out" <<'PY'
import json, sys
dumps = [json.loads(l[l.index("PROV ") + 5:]) for l in open(sys.argv[1], errors="replace") if "PROV {" in l]
models = {"claude-sub": ["sonnet", "opus", "haiku"], "agy-sub": ["gemini-3.8-flash-low", "gemini-3.8-pro"], "opencode": [], "codex-sub": ["default", "gpt-5.2-codex", "gpt-5.2"],
          "ollama-cloud": ["gpt-oss:120b", "qwen3-coder:480b"], "ollama": ["qwen3.8:27b", "llama4:8b"]}   # fake-daemon.py MODELS
want = ["ollama", "ollama", "agy-sub", "opencode", "codex-sub", "ollama-cloud", "ollama"]   # claude-sub's step is quiet: its slow reply must not show
bad = []
if [d["at"] for d in dumps] != want:
    bad.append(f"expected dumps for {want}, got {[d['at'] for d in dumps]}")
for d in dumps:
    p, m = d["at"], models[d["at"]]
    for who, key, mk, ek in (("chat", "chat", "models", "error"), ("live", "live", "liveModels", "liveError")):
        if d[key] != p:
            bad.append(f"{p}: the {who} provider is {d[key]}")
        if d[mk] != m:
            bad.append(f"{p}: the {who} dropdown holds {d[mk]}, not {m} (a stale reply, or the list was not loaded)")
        if p == "opencode":
            if "opencode auth login" not in d[ek] or (who == "chat" and "opencode auth login" not in d["fix"]):
                bad.append(f"{p}: a failed list must show the error and the fix: {d[ek]!r} {d['fix']!r}")
        elif d[ek]:
            bad.append(f"{p}: unexpected error {d[ek]!r}")
    for mk, kk in (("models", "model"), ("liveModels", "liveModel")):
        first = models[p][0] if models[p] else ""
        if d[kk] != first:
            bad.append(f"{p}: the model is {d[kk]!r}, not the first entry {first!r}")
for m in bad:
    print("FAIL", m)
print(f"providers: {len(dumps)} switches checked, {len(bad)} problems")
sys.exit(1 if bad else 0)
PY
fi
# MEETINGAI_GEOMETRY=1: the harness dumped every control and text; fail on misalignment, clipping, cut text, overflow
if [ "${MEETINGAI_GEOMETRY:-}" = 1 ]; then
    grep -a "GEO {" "$work/qs.out" > "$out/geometry.log" || true
    python3 "$here/tests/check-geometry.py" "$out/geometry.log"
    if [ "$scenario" = compact ]; then   # the compact view showed the answer, its Copy and the way back
        # one snapshot (before the harness opens Settings at 16 s) with Copy and Full view and no full-view header,
        # and room for at least two lines of the answer once it has arrived
        grep -a '"n":"expandButton"' "$out/geometry.log" | grep -a '"n":"copyAnswer"' | grep -avq '"n":"settings"' \
            || { echo "FAIL (compact): no snapshot of the compact view with Copy and Full view" >&2; exit 1; }
        python3 - "$work/qs.out" <<'PY' || exit 1
import json, sys
d = [json.loads(l[l.index("COMPACT ") + 8:]) for l in open(sys.argv[1], errors="replace") if "COMPACT {" in l]
room = [x["answerRoom"] / x["answerLine"] for x in d if x.get("compact") and x.get("answerRoom", 0) > 0]
if not room or max(room) < 2:
    sys.exit(f"FAIL (compact): the answer gets {max(room) if room else 0:.1f} lines of room, want at least 2")
pos = [x for x in d if x.get("compact")]
if not pos or not all(p["geom"]["x"] > p["screen"][0] / 2 and 0 < p["geom"]["y"] < p["screen"][1] / 4 and p["geom"]["x"] + p["geom"]["w"] <= p["screen"][0] for p in pos):
    sys.exit(f"FAIL (compact): the card must sit top right on the screen: {[(p['geom'], p['screen']) for p in pos][:2]}")
PY
    fi
fi
ls "$out"
