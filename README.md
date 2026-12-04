# nixarchy-meetingai

A meeting copilot for [Omarchy](https://omarchy.org) on NixOS (Nixarchy). It
listens to your calls, writes a live transcript, answers questions while you
talk, suggests what to ask next, and turns each meeting into notes you can
search later. It runs on your own machine: transcription is local
(Parakeet), and answers come from the AI subscriptions you already have,
or from local models.

- **Daemon:** `nixarchy-meetingai`, a Rust user service that records,
  transcribes, talks to the AI providers and keeps an encrypted local database.
- **UI:** the Omarchy shell plugin `nixarchy.meetingai` (an overlay and a bar
  widget), built with Quickshell and following your Omarchy theme.
- **Agents:** an MCP server, so Claude Code, Codex or agy can read and drive it.


## Getting started

### 1. Requirements

- NixOS with Nixarchy (Omarchy shell on Hyprland) and Home Manager.
- PipeWire (for the microphone and the call audio).
- At least one way to get answers (see [Providers](#providers)): a Claude or
  ChatGPT subscription CLI, Antigravity, OpenCode, an Ollama Cloud key, or a
  local [Ollama](https://ollama.com).
- About 1.1 GB of free RAM while Parakeet speech-to-text is loaded (CPU only, no GPU needed).

### 2. Add the flake

```nix
{
  inputs.nixarchy-meetingai = {
    url = "github:olafkfreund/nixarchy-meetingai/refactor/omarchy-quickshell-rewrite";
    inputs.nixpkgs.follows = "nixpkgs";
    # Optional: only if you already have this input, so both share one copy.
    inputs.nixarchy-meeting-mode.follows = "nixarchy-meeting-mode";
  };
}
```

Then, in your Home Manager configuration:

```nix
{ inputs, ... }:
{
  imports = [ inputs.nixarchy-meetingai.homeManagerModules.default ];
  programs.nixarchy-meetingai.enable = true;
}
```

Rebuild. This installs the binary, the user service
`nixarchy-meetingai`, the shell plugin, the Parakeet speech model (about
640 MB, downloaded once at build time), the call-detection plugin and a keybinding fragment.

### 3. Two one-time steps

Nixarchy installs plugins but leaves turning them on to you, and your
`bindings.lua` is yours to edit:

```bash
omarchy plugin enable nixarchy.meetingai --section right
```

Add this line to `~/.config/hypr/bindings.lua`:

```lua
pcall(require, "hypr.meetingai-binds")
```

Home Manager prints this line once, at activation, while `bindings.lua`
lacks it.

### 4. Sign in to a provider

Sign in once with the CLI you want to use (details in [Providers](#providers)):

```bash
claude            # Claude subscription
codex login       # ChatGPT subscription
agy               # Antigravity (Google subscription)
opencode auth login
```

### 5. First run

Press `SUPER + ALT + M` to open the overlay. If something is missing (the
service is not running, no provider is ready, speech-to-text is down), a
**Finish setting up** card says what to do next. Then:

1. Pick a mode in the header (see [Modes](#modes)).
2. Press the record button (or `SUPER + ALT + R`). A red dot and **REC**
   timer show in the header and on the bar while recording.
3. Ask anything in the composer at the bottom, or let the copilot answer the
   questions the other side asks.
4. Stop (`SUPER + ALT + SHIFT + R`). The notes are written when you stop.

Click the bar's dot for **Start/Stop recording**, **Pause/Resume**, **Open
Meeting AI**, **Meetings** (past meetings), **New** and **Quit Meeting AI…**
(which stops the service, not just the recording). Beside the dot, one chip
at most says **Paused**, **Mic off** or **Sys off**, that an answer is ready,
or **Cloud** when chat or speech leaves this machine.

## Modes

Pick one from the mode menu in the header.

| Mode | For | What you get |
| --- | --- | --- |
| **Assist** | any call | answers to the questions asked, suggestions, notes |
| **Interview me** | you are the candidate | short talking points for each question you are asked |
| **Team** | recurring team meetings | actions, decisions and questions pulled out live, linked across a series |
| **Interview someone** | you are the interviewer | a question bank from the CV, follow-up probes, evidence notes |

### Team meetings

Each team meeting belongs to a **series** (for example "Weekly platform
sync"); choose or create one before you record.

- **Items:** actions, decisions and questions appear as you talk, as
  drafts, and are settled when you stop. Edit, mark done, drop, or unlink.
- **Last time:** the previous meeting of the series, its recap and the items
  still open.
- **Earlier task?** When the talk returns to an open item from an earlier
  meeting, a callout offers Discussed, Done or Not related (at most one every
  three minutes).
- **Search:** recaps are searchable together with titles and transcripts.

### Interviews you run

The copilot helps you ask; it never judges the candidate.

- **Before:** in Settings, Candidate, create the candidate, attach the CV and
  the job description, and generate a question bank. Every question quotes
  the CV or job text it came from; questions whose quote is not in the
  documents are dropped. Edit, reorder, add and delete freely.
- **During:** a question you say aloud is marked asked; mark questions
  covered or skipped and keep an evidence note for each. After each answer
  you get one to three follow-up probes that quote what the candidate said.
- **After:** the recap lists each question, what the candidate said and the
  gaps to verify.
- **Limits:** no scores, ratings, rankings, hire or no-hire advice, and no
  guesses about emotion, personality, confidence or honesty. The prompts
  forbid them, and a filter withholds any answer, title, note or generated
  question that contains one (quotes of the candidate's own words excepted).
- **Consent:** recording in this mode always asks you to confirm that the
  candidate has been told. Agents cannot give that consent.
- **Local-only:** switch it on per candidate. Speech-to-text then stays on
  Parakeet (or an OpenAI-compatible server on this machine) and every model call goes to a local Ollama on this machine;
  anything else is refused, and agents cannot read that interview.
- **Deletion:** "Delete candidate…" removes the candidate, their documents,
  questions, the interview's transcript, notes and chats, in one step.

You are responsible for using this lawfully: tell candidates, keep their data
only as long as you need it, and make hiring decisions yourself.

## Providers

| Provider | How to sign in | Live answers |
| --- | --- | --- |
| Claude (subscription) | run `claude` once and log in | yes |
| Antigravity (subscription) | run `agy` once and sign in with Google | typed questions and notes |
| OpenCode | `opencode auth login`; uses any model OpenCode can reach | yes |
| ChatGPT / Codex (subscription) | `codex login`, choose ChatGPT | typed questions and notes |
| Ollama Cloud | an API key (see [Configuration](#configuration)) | yes |
| Ollama (local) | none; uses `127.0.0.1:11434` | yes |
| Custom | presets for OpenRouter, Mistral, Groq, DeepSeek, Together, LM Studio and vLLM, plus your key | yes |

- **Settings, Providers** shows which providers are ready and the command
  to fix the ones that are not.
- **Add provider** (same tab) picks a preset (chat or speech; the local ones
  such as LM Studio and vLLM need no key), lets you change the name, endpoint
  and model, and saves the key in the vault. **Test connection** sends one
  short request to that provider with the key, only when you click it. Your
  providers are listed under **Your providers**, with **Use for chat** or
  **Use for speech** (**Use for chat** sets only the chat provider; the live-answer
  provider stays as it is), **Edit** and **Remove**. Removing the one in use falls
  back to the default; a provider fixed in your Nix settings is not changed.
  Several providers from one preset are allowed (for example two keys).
- **Fallback:** if the chosen provider fails, typed questions try Claude,
  Antigravity, OpenCode, Codex, Ollama Cloud, then Ollama. Live answers skip
  the slower Antigravity and Codex.
- The subscription CLIs run without tools, MCP servers or saved sessions; the
  daemon only asks them for text. Keys live in the encrypted local vault and
  never cross the daemon's socket.
- Using a subscription CLI from another program is subject to that
  service's terms and limits.

### Speech-to-text

| Provider | Where it runs | Notes |
| --- | --- | --- |
| Parakeet (default, `parakeet-local`) | in the daemon, on the CPU | NVIDIA Parakeet TDT 0.6B v3; about 1.1 GB RAM while loaded; 25 European languages, detected automatically |
| Deepgram (`deepgram-stt`) | cloud | a key in Providers, or an agenix file: `deepgram.keyFile = config.age.secrets.api-deepgram.path;` (a key in Providers wins); `deepgram.region = "eu"` uses `api.eu.deepgram.com`; every request opts out of model improvement |
| OpenAI-compatible (`openai-compatible-stt`) | your server | any server with `/v1/audio/transcriptions` (a whisper server, vLLM, Groq, OpenAI): `settings.speechProvider = "openai-compatible-stt"`, `settings.speechBaseUrl` and `settings.speechModel` (required). whisper.cpp's `whisper-server` works when started with `--inference-path /v1/audio/transcriptions` |

A custom speech record sends only what you configured, so add
`mip_opt_out=true` to its URL to opt out with Deepgram.

OpenAI shuts `whisper-1` down on February 26, 2027. A `whisper-1` model that
points at OpenAI (a saved OpenAI speech provider, or `settings.speechModel`
with an `api.openai.com` `speechBaseUrl`) is moved to `gpt-transcribe` at start,
with a notice. Other servers keep their model. A `settings.speechModel` declared
in Nix must be changed in Nix.

whisper.cpp was removed in favour of Parakeet; the `whisper.*` options now
fail with a message saying so. A saved `whisper-local` choice becomes
`parakeet-local` once, with a notice. For Deepgram or OpenAI-compatible setups
only, set `parakeet.enable = false` to leave the model out of the closure.

### Languages

Parakeet detects the language itself and takes no language input. A meeting's
language (the picker above the composer in the meeting view) sets the language of
answers and notes, over the answer language setting, and steers engines that
accept a language. Choosing English clears the choice.

Parakeet has no Norwegian: a Norwegian call on Parakeet comes out wrong, as
Swedish-looking text, and Norwegian is not offered while Parakeet is the engine.
Deepgram can do Norwegian, but it sends the audio to the cloud. If you use it,
set `deepgram.region = "eu"` to keep processing in the EU. Every request opts
out of model improvement.

The local Norwegian engine (NB-Whisper) was removed. A saved `whisper-nb-local`
choice becomes `parakeet-local` once, with a notice, and a saved Norwegian speech
language is cleared on Parakeet; it stays on Deepgram and other engines that accept
it. The `whisperNb.*` options now fail with a message saying so.

The global `speech_language` setting still exists, in Nix and in the settings search,
mainly for cloud engines. Choosing English in a meeting means "no override", so a global
language still applies, and the picker shows it. A language the engine cannot do, such
as `settings.speechLanguage = "nb"` on Parakeet, is refused when recording starts.
The measurements that led to its removal are in
[docs/eval/2026-11-norwegian-stt.md](docs/eval/2026-11-norwegian-stt.md).

### Fully offline

With Parakeet, transcription is local. Choose Ollama for answers and notes and
nothing leaves the machine. Large local models can take a while to load the
first time; the answer card shows "Loading model…" meanwhile.

## Configuration

### Home Manager options

Everything is configured under `programs.nixarchy-meetingai`: the services
(autostart, log level, the Parakeet model), the
Ollama Cloud key and the local Ollama address, the app's settings (as defaults,
or locked with `settings.enforce`), the plugin and call detection, and the
keybindings. The full list is in [Nix options](#nix-options).

Example with an agenix secret and a few settings:

```nix
programs.nixarchy-meetingai = {
  enable = true;
  ollamaCloud.keyFile = "/run/agenix/api-ollama";
  settings = {
    chatProvider = "ollama-cloud";
    chatModel = "gpt-oss:120b";
    speechProvider = "parakeet-local";
  };
};
```

Settings are defaults: applied once, and what you change in the app wins
afterwards (a value you change in Nix is applied once more). With
`settings.enforce = true` they are written at every start and the app shows
them locked with "Set in Nix". Profiles and prompts stay in the app.

### In the app (Settings)

- **Providers and models:** the provider and model for typed questions and
  for live answers, separately.
- **Pace:** how quickly the copilot answers what the other side asks.
- **Smart follow-ups:** suggested next questions, on or off.
- **Speech:** speech-to-text provider and model, microphone and output device.
  The language is chosen in the meeting view.
- **Text size** and **Reduce motion**.
- **Auto-record calls:** start notes by itself when a call is detected
  (never in Interview someone mode).
- **Let AI agents start recording:** off by default.
- **Prompts:** every prompt per mode, editable, with a reset.
- **Profiles:** your role, context and documents, reused across meetings.
- **Export meetings** and **Export folder:** see below.

### Exporting meetings

When a meeting finishes, it is written to a folder of plain files, and
written again whenever its notes are regenerated:

```text
<export folder>/2026-10-30 Staff platform interview/
├── notes.md        # summary, action items, decisions, open questions, transcript
├── screenshots/    # the screenshots taken during the meeting
└── documents/      # for an interview: the CV and job description as attached
```

- The first time, the overlay asks where to save them (**Choose folder…**
  or **Not now**). Change it later in Settings, or fix it with
  `settings.exportFolder`. Any folder works, including an Obsidian vault:
  the links are standard Markdown.
- In the Library's Restore tab, select a meeting to read its notes. On a wide
  card they appear in a column to the right of the list; on a narrow one they
  replace the list, with **Back to sessions** (or Escape) to return. Restore
  is still one click on the row.
- **Export now** in the Library exports any meeting on demand. Screenshots
  and original documents are only kept from this version on, so older
  meetings export without them (a document's text is exported as `.md`).
- A renamed meeting's folder is renamed with it. The app rewrites
  `notes.md`, `screenshots/` and `documents/`; any other file you put in
  the folder is left alone.
- The export is the one place meeting data leaves the encrypted database.
  The files are readable by you only, but if the folder syncs, they sync.
  Interviews are exported too (`local_only: true` in the frontmatter marks
  a local-only one). Voice data, keys and settings are never exported.

### Automatic screenshots

While recording a call, turn on **Auto screenshots** in the meeting view. It captures the meeting window only (`grim -T`), wherever it is and whatever covers it. It's off by default and has no global setting, so you choose it for each meeting. Auto-record never turns it on.

It needs a meeting-mode that names the call's window (state file schema 2). With an older one, or when there is no meeting window or several windows could be it, it is refused with the reason. While on, it pauses, and says why, when the call ends or a stop countdown runs, the window closes (press it again to pick up the new window), a browser window shows another tab, the window is hidden and not repainting, or the screen is locked. It never falls back to the screen or another window. The manual region screenshot key still lets you drag an area.

It captures every 5 minutes, starting 5 minutes after you turn it on, and twice (after 4 and 10 seconds) when either side says a phrase such as "share my screen", "here's the document" or "next slide". Frames that look almost the same as the last one aren't stored. It stops at 60 per meeting, and switching it off and on doesn't reset that.

The Library lists a meeting's screenshots beside its notes, where you can preview or delete each one.

**What to know before using it:**

- **It captures the meeting window even when you can't see it,** so watch the indicator. Anything shown inside that window is captured, such as a chat in the same Teams window. You also need to be allowed to capture what others share.
- **Automatic screenshots never go to a model.** Agents using MCP can't read or start them. The daemon can't stop other programs running as you, which can ask it for them or read the export folder.
- **A locked screen is never captured.** This relies on `hyprctl locked`, so it needs Hyprland. If the lock state can't be read, nothing is captured and the app warns you once.
- **Local-only interviews refuse it,** and interview mode needs recording consent. If a meeting turns Local-only or no longer has consent, capture stops and the app tells you. Screenshots already taken stay in that meeting and are still included if you export it.
- **Images are full resolution.** On a 2560×1440 screen we measured about 0.6 MB each, so a full 60 is about 40 MB in the database, or about 90 MB for an area across two monitors. Busy or video-heavy frames may be larger.
- **Exports are plain files** named `auto-NN`, and the export folder may sync elsewhere. Deleting a screenshot also removes the app's file from the meeting's export folder. Files you changed, or copied under another name, stay. With automatic export off, or if you've since changed the export folder, the notes there keep its caption, and the app tells you. Copies already synced elsewhere are not removed.

### Keybindings

| Action | Key |
| --- | --- |
| Overlay | `SUPER + ALT + M` |
| Start recording | `SUPER + ALT + R` |
| Stop recording | `SUPER + ALT + SHIFT + R` |
| Toggle microphone | `SUPER + ALT + SHIFT + M` |
| Toggle system audio | `SUPER + ALT + S` |
| Region screenshot | `SUPER + ALT + SHIFT + S` |
| Catch me up on the last 5 minutes | `SUPER + ALT + SHIFT + U` |
| Ask about what was just said | `SUPER + ALT + SHIFT + Q` |
| Bookmark this moment | `SUPER + ALT + SHIFT + K` |
| Past meetings | `SUPER + ALT + SHIFT + L` |
| Pause or resume recording | `SUPER + ALT + SHIFT + H` |

Catch-up and ask open the overlay at the answer. The catch-up window is
`settings.catchUpMinutes` (1 to 60). Each key runs
`omarchy-shell meetingai <catchUp|askRecent|bookmark|meetings|pause>`, and
any key can be set to null under `keybindings`.

Inside the overlay: `1`, `2`, `3` send a suggestion; `Escape` closes a
dialog, then a drawer, then the overlay; everything is reachable with `Tab`.

### Calls

The [nixarchy-meeting-mode](https://github.com/olafkfreund/nixarchy-meeting-mode) plugin is the only
detector; the Home Manager option `callDetection.enable` (on by default) installs it. meetingai reads its
state file `$XDG_RUNTIME_DIR/meeting-mode.json` and reacts to the call state, never to whether Meeting
Mode is switched on (switching it on by hand is not a call).

- **Maybe** is a browser holding the microphone that nothing has confirmed yet. The bar shows a dim dot and
  nothing else.
- **Call** is a call app holding the microphone, or a browser call that a meeting window title, a screen
  share or one minute of continuous microphone confirms (a newer meeting-mode confirms a browser call only by
  its own window's title).
  The bar tooltip and the meeting view name the window taken as the meeting, or say "no meeting window" or
  "several possible windows". The bar shows an outlined dot and a **Take notes?**
  chip with the app's glyph, and a notification with a "Take notes" button. Click the chip to start (it
  names the session after the call window), right-click to dismiss it for this call. The record hotkey and
  `omarchy-shell meetingai offer` do the same. Auto-record calls
  (`settings.autoRecordOnCall`) starts the notes at once instead, except in interviewer mode, where
  consent stays manual and the offer is shown.
- **Call ends** while recording notes that belong to the call (started during it, or, with a newer meeting-mode, already running when it
  started): the bar shows **Notes stop in 30 s · Keep**, which Do Not Disturb cannot hide, and a
  notification with **Keep recording**, which it may. Keep lets the notes run on. If the call comes back within the 30 s, nothing
  stops. Notes that don't belong to the call get a "Stop notes" offer instead. The daemon decides this
  itself, so it works without the shell and from the CLI. If a call in a different app (another window
  class) starts while the notes still belong to the old call, the old notes stop at once; when they are
  saved, the new call gets its own notes, or the offer to start them. Two meetings in a row in the same
  app share one note.
- **No sound:** after `settings.inactivityStopMinutes` (default 10, 0 for off) with no microphone sound and
  no call, the same 30 s countdown stops the notes. During a call it only shows **No sound for N min · Stop
  notes**, and stops after three times that with no sound on either side, for apps that keep the microphone
  after the meeting.
- **No detector:** if the state file is still missing 30 seconds after start, Settings says "Call
  detection is off: enable the meeting-mode plugin" with the command. A state file whose writer has
  exited is ignored.

**Calendar (optional, off by default).** With `settings.calendarEnabled` the daemon runs
`gog calendar events` (read-only, with your own `gog` login) for now plus or minus ten minutes, every five
minutes while idle and whenever the call state changes. An event with a Meet, Teams or Zoom link names the
session and is written to `$XDG_RUNTIME_DIR/nixarchy-meetingai/calendar.json` (mode 0600) for meeting-mode to
use as a confirmer. A missing or logged-out `gog` is silently skipped.

**Privacy.** Window and event titles stay in memory, the two runtime files and the session name. They are
never written to logs or notifications (log lines and notifications name only the app).

The old meeting-mode `onStart` and `onEnd` hooks that called `ctl record.start` are no longer needed: remove
them.

## Ask your agents

`programs.nixarchy-meetingai.skills.enable` (default on) installs a `meetingai`
skill for Claude Code, Codex and agy. Ask "show me my latest meeting notes",
"what did we agree about X" or "search my meetings for Y"; the agent reads them
read-only through `nixarchy-meetingai ctl --agent`, which the app enforces:
it refuses every command except reads and never shows local-only interviews. What it reads goes to that agent's
own provider. The skill links into `~/.claude/skills`, `~/.agents/skills` and
`~/.gemini/antigravity/skills`; an existing file at one of those paths makes
activation fail, so move it first or set `skills.enable = false`.
An agent's question never takes or sends an image.

An agent never gets your images. It can read the text around them: your
questions, the answers and follow-up suggestions, which can name an image's
file. That's what an agent can already read about anything else. Starting a new
session or reopening a meeting from an agent keeps a screenshot that's waiting
for your question.

The agent flag is chosen by the caller: any program running as you can reach
the daemon without it. It keeps an agent that follows the skill read-only and
away from local-only interviews; it is not a sandbox for software you do not
trust.

## Nix options

Generated by `nix build .#docs` (a flake check keeps it current).

<!-- nix-options:begin -->
## programs\.nixarchy-meetingai\.enable



Whether to enable the nixarchy-meetingai daemon, its Quickshell plugin and local speech-to-text\.



*Type:*
boolean



*Default:*

```nix
false
```



*Example:*

```nix
true
```



## programs\.nixarchy-meetingai\.package



The nixarchy-meetingai package\.



*Type:*
package



*Default:*

```nix
nixarchy-meetingai.packages.${system}.default
```



## programs\.nixarchy-meetingai\.autostart

Start the services with the graphical session\.



*Type:*
boolean



*Default:*

```nix
true
```



## programs\.nixarchy-meetingai\.callDetection\.enable



Also install the nixarchy-meeting-mode plugin (call detection) through ` programs.nixarchy.plugins `,
unless you already declare a ` nixarchy.meeting-mode ` entry there\. Needs nixarchy; ignored without it\.



*Type:*
boolean



*Default:*

```nix
true
```



## programs\.nixarchy-meetingai\.deepgram\.keyFile



Path to a Deepgram key file, read by the daemon at runtime\. A vault key takes precedence\.



*Type:*
null or string



*Default:*

```nix
null
```



*Example:*

```nix
"/run/agenix/deepgram"
```



## programs\.nixarchy-meetingai\.deepgram\.region



Deepgram API region: ` eu ` processes audio in the EU\. Both regions opt out of model improvement\.



*Type:*
null or one of “us”, “eu”



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.echoCancel\.enable



Load PipeWire’s WebRTC echo canceller with the default sink’s monitor as the reference and
expose the result as the ` meetingai-echo-cancel-source ` source, which the daemon records as the
microphone when present\. The system default source is not changed\.
It takes effect after PipeWire restarts or at the next login
(` systemctl --user restart pipewire pipewire-pulse wireplumber `)\.



*Type:*
boolean



*Default:*

```nix
true
```



## programs\.nixarchy-meetingai\.extraEnvironment



Extra environment for the daemon service\. Never put secrets here: it lands in the Nix store\.



*Type:*
attribute set of string



*Default:*

```nix
{ }
```



*Example:*

```nix
{
  HTTPS_PROXY = "http://proxy:3128";
}
```



## programs\.nixarchy-meetingai\.keybindings



Hyprland keys, written to ` ~/.config/hypr/meetingai-binds.lua `:
overlay, record, stop, mic, system, screenshot, catchup (catch me up on
the last minutes), ask (about what was just said), bookmark (this
moment), meetings (past meetings) and pause (pause or resume)\.
Load it from bindings\.lua with ` pcall(require, "hypr.meetingai-binds") `;
activation prints that line once when bindings\.lua lacks it\.
Set an entry to null to drop it\.



*Type:*
attribute set of (null or string)



*Default:*

```nix
{
  ask = "SUPER + ALT + SHIFT + Q";
  bookmark = "SUPER + ALT + SHIFT + K";
  catchup = "SUPER + ALT + SHIFT + U";
  meetings = "SUPER + ALT + SHIFT + L";
  mic = "SUPER + ALT + SHIFT + M";
  overlay = "SUPER + ALT + M";
  pause = "SUPER + ALT + SHIFT + H";
  record = "SUPER + ALT + R";
  screenshot = "SUPER + ALT + SHIFT + S";
  stop = "SUPER + ALT + SHIFT + R";
  system = "SUPER + ALT + S";
}
```



## programs\.nixarchy-meetingai\.layerRules\.blur



Whether to enable blur behind the overlay (a Hyprland layer rule in ` ~/.config/hypr/meetingai-binds.lua `)\.



*Type:*
boolean



*Default:*

```nix
false
```



*Example:*

```nix
true
```



## programs\.nixarchy-meetingai\.layerRules\.noAnimation



Whether to enable no open or close animation for the overlay (a Hyprland layer rule in ` ~/.config/hypr/meetingai-binds.lua `)\.



*Type:*
boolean



*Default:*

```nix
false
```



*Example:*

```nix
true
```



## programs\.nixarchy-meetingai\.logLevel



Daemon log level (` RUST_LOG ` for the daemon’s own crate)\.



*Type:*
one of “error”, “warn”, “info”, “debug”, “trace”



*Default:*

```nix
"info"
```



## programs\.nixarchy-meetingai\.ollama\.url



Address of the Ollama server, ` https://... ` or ` http:// ` on localhost, 127\.0\.0\.1 or \[::1]
(anything else is refused by an assertion, since the app would hide the provider)\. It wins
over a base URL stored in the app\. Only a loopback address counts as local for
local-only interviews\.



*Type:*
string



*Default:*

```nix
"http://127.0.0.1:11434"
```



## programs\.nixarchy-meetingai\.ollamaCloud\.environmentFile



File with ` OLLAMA_API_KEY=... `, read by the daemon service (systemd ` EnvironmentFile `)\.
Give a path outside the Nix store; the key is never copied into the store\.
Without it, add the key in the Library, Providers tab\.



*Type:*
null or string



*Default:*

```nix
null
```



*Example:*

```nix
"/run/secrets/ollama-cloud.env"
```



## programs\.nixarchy-meetingai\.ollamaCloud\.keyFile



File holding only the Ollama Cloud key (for example an agenix secret)\. The daemon reads
this path itself (` NIXARCHY_MEETINGAI_OLLAMA_KEY_FILE `), so the key never enters the Nix
store; a missing file just means no key (logged once at warn)\. It wins over ` environmentFile `
and the key added in the app; do not set both options\.



*Type:*
null or string



*Default:*

```nix
null
```



*Example:*

```nix
"/run/agenix/ollama-cloud"
```



## programs\.nixarchy-meetingai\.parakeet\.enable



Give the daemon the local Parakeet speech model (640 MB in the closure)\. Turn off only for Deepgram or OpenAI-compatible setups; the daemon then reports Parakeet as not ready\.



*Type:*
boolean



*Default:*

```nix
true
```



## programs\.nixarchy-meetingai\.parakeet\.model



The Parakeet speech model for ` speechProvider = "parakeet-local" `: a directory with ` encoder.int8.onnx `, ` decoder.int8.onnx `, ` joiner.int8.onnx ` and ` tokens.txt ` (NVIDIA Parakeet TDT 0\.6B v3, CC-BY-4\.0)\. The daemon gets it as ` NIXARCHY_MEETINGAI_PARAKEET_DIR `\. Once Parakeet has been used the model stays loaded (about 1\.1 GB RAM) while the daemon runs\.



*Type:*
package



*Default:*

```nix
pkgs.callPackage ./nix/parakeet-model.nix { }
```



## programs\.nixarchy-meetingai\.plugin\.enable



Install the Quickshell plugin: through ` programs.nixarchy.plugins ` when nixarchy is imported,
else into ` ~/.config/omarchy/plugins `\. Enabling it in the shell and placing its bar
widget stay a one-time step (` omarchy plugin enable nixarchy.meetingai `)\.



*Type:*
boolean



*Default:*

```nix
true
```



## programs\.nixarchy-meetingai\.settings\.autoRecordOnCall



Start recording when a call begins\.



*Type:*
null or boolean



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.autoResponse



Which utterances get an automatic answer\.



*Type:*
null or one of “off”, “questions”, “pauses”



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.calendarEnabled



Name sessions from the calendar (read-only, through ` gog `; off by default)\.



*Type:*
null or boolean



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.catchUpMinutes



Minutes of the meeting the catch-up key summarises (default 5)\.



*Type:*
null or integer between 1 and 60 (both inclusive)



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.chatModel



Model for chat answers\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.chatProvider



Provider for chat answers\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.enforce



Without this the values above are defaults: applied once, and the app wins afterwards
(a changed Nix value is applied once more)\. With it they are written at every start and
the app shows them locked with “Set in Nix”\.

A default that you remove and later add back with the same value is not applied again
(the app remembers a hash of each value it has applied)\. To force it, change the value
or set this option\.



*Type:*
boolean



*Default:*

```nix
false
```



## programs\.nixarchy-meetingai\.settings\.exportFolder



Folder for exported meeting notes, screenshots and documents (plain files; readable by you only)\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.extra



Settings without a typed option, by key, as strings\. Never a secret (` api_key ` is refused)\.



*Type:*
attribute set of string



*Default:*

```nix
{ }
```



*Example:*

```nix
{
  capture_delay_seconds = "3";
}
```



## programs\.nixarchy-meetingai\.settings\.inactivityStopMinutes



Stop notes after this many minutes with no sound (0 is off)\.



*Type:*
null or integer between 0 and 240 (both inclusive)



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.liveModel



Model for automatic live answers\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.liveProvider



Provider for automatic live answers\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.mcpAllowRecord



Let MCP clients start recording\.



*Type:*
null or boolean



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.meetingMode



Meeting mode\.



*Type:*
null or one of “general”, “interview”, “team_meeting”, “interviewer”



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.reduceMotion



Reduce motion\.



*Type:*
null or boolean



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.responseLanguage



Answer language (` Auto ` follows the question)\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.responseLength



Answer length\.



*Type:*
null or one of “Short”, “Medium”, “Auto”



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.responsePace



How soon automatic answers start\.



*Type:*
null or one of “Fast”, “Balanced”, “Relaxed”



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.smartFollowUps



Suggest follow-up questions\.



*Type:*
null or boolean



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.speechBaseUrl



Base URL for OpenAI-compatible speech; must be set for that provider\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.speechLanguage



Speech language code; empty detects it\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.speechModel



Speech-to-text model\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.speechProvider



Speech-to-text provider (` parakeet-local ` (the default), ` deepgram-stt `, or ` openai-compatible-stt `)\.



*Type:*
null or string



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.settings\.textScale



Overlay text size in percent\.



*Type:*
null or integer between 80 and 160 (both inclusive)



*Default:*

```nix
null
```



## programs\.nixarchy-meetingai\.skills\.enable



Link the ` meetingai ` agent skill into ` ~/.claude/skills `, ` ~/.agents/skills ` (Codex)
and ` ~/.gemini/antigravity/skills ` (agy), so they can read your meetings through ` ctl `\.
Existing files at those paths make activation fail\.



*Type:*
boolean



*Default:*

```nix
true
```



## programs\.nixarchy-meetingai\.speakerModel



The speaker-embedding model (3D-Speaker CAM++, Apache-2\.0, 28 MB) used to tell the owner’s voice from others in the room\. The daemon gets the file path as ` MEETINGAI_SPEAKER_MODEL `; it is only loaded once a voice sample exists\.



*Type:*
package



*Default:*

```nix
pkgs.callPackage ./nix/speaker-model.nix { }
```


<!-- nix-options:end -->

## Use from AI agents

`nixarchy-meetingai mcp` is an MCP server over stdio; the daemon must be
running. Register it once per client:

```bash
claude mcp add --scope user meetingai -- nixarchy-meetingai mcp
codex mcp add meetingai -- nixarchy-meetingai mcp
agy mcp add meetingai nixarchy-meetingai mcp
```

Tools: `meeting_status`, `transcript_get`, `current_answer`, `ask`,
`meetings_list`, `meeting_notes`, `meeting_items`, `series_list`,
`notes_regenerate`, `session_new`, `session_restore`, `record_start`,
`record_stop`, `settings_set`. Resources: `meeting://current/transcript`,
`meeting://{id}/transcript`, `meeting://{id}/notes`.

- `record_start` is refused unless you turn on "Let AI agents start
  recording"; agents cannot change that setting, the API key, or give
  interview consent.
- Local-only interviews are invisible to agents.
- The overlay shows a quiet notice when an agent records or asks something.
- Whatever an agent reads goes to that agent's own provider.

The same commands work from a shell: `nixarchy-meetingai ctl state.get`.

## Privacy and data

- Audio is transcribed locally and not stored; transcripts, notes and keys are
  kept in an encrypted database in your data directory.
- Text goes to a cloud provider only when you choose one; local-only
  interviews never do.
- Delete a meeting from Settings, Restore; delete an interview's data with
  "Delete candidate…".
- A database from before encryption is converted once. The old unencrypted
  file is replaced, not wiped, so its contents can stay recoverable from
  free disk space. Use full-disk encryption if that matters to you.

### Back up and restore meeting history

A Markdown export is separate from a history backup. To keep searchable
transcripts, notes, and stored attachments, back up `nixarchy-meetingai.db`
and its matching `.db.key` inside an independently encrypted archive. Keep
the age identity needed to decrypt the archive somewhere you can recover.
The provider vault, settings, and plaintext exports are separate files.

Finish recording, stop the daemon with `systemctl --user stop nixarchy-meetingai`,
and close any manually started copy. Keep it stopped until the backup completes.
If the WAL is nonempty, open and stop the daemon cleanly before retrying. Use
an absolute, unused backup path and your own age public recipient.

```bash
meetingai_backup=/absolute/path/meeting-history.tar.age
meetingai_recipient=age1replace_with_your_public_recipient

(
  set -euo pipefail
  umask 077
  : "${XDG_RUNTIME_DIR:?Set XDG_RUNTIME_DIR to the active daemon runtime directory}"
  data="${XDG_DATA_HOME:-$HOME/.local/share}/nixarchy-meetingai"
  db=nixarchy-meetingai.db
  if nixarchy-meetingai ctl state.get >/dev/null 2>&1; then
    echo "The daemon is still running. Backup aborted." >&2
    exit 1
  fi
  for file in "$data/$db" "$data/$db.key"; do
    if [[ ! -f "$file" || -L "$file" ]]; then
      echo "Expected a regular file at $file. Backup aborted." >&2
      exit 1
    fi
  done
  test ! -s "$data/$db-wal" || { echo "The WAL is nonempty. Backup aborted." >&2; exit 1; }
  pending=$(mktemp -- "$meetingai_backup.XXXXXXXX") || exit 1
  trap 'rm -f -- "$pending"' EXIT
  tar -C "$data" -cf - -- "$db" "$db.key" |
    age -r "$meetingai_recipient" > "$pending" || exit 1
  ln -- "$pending" "$meetingai_backup"
)
```

Restore into a new private profile first. Set `meetingai_identity` to the
path of your age identity file. The extractor below accepts exactly the two
expected regular files, and a failed decryption or extraction discards the
staging profile.

```bash
meetingai_identity=/absolute/path/to/age-identity.txt
meetingai_stage=$(
  set -euo pipefail
  umask 077
  data_root="${XDG_DATA_HOME:-$HOME/.local/share}"
  mkdir -p -- "$data_root" || exit 1
  stage=$(mktemp -d -- "$data_root/meetingai-restore.XXXXXXXX") || exit 1
  trap 'rm -rf -- "$stage"' EXIT
  mkdir "$stage/nixarchy-meetingai" || exit 1
  age -d -i "$meetingai_identity" "$meetingai_backup" |
    python3 -c '
import pathlib, shutil, sys, tarfile

destination = pathlib.Path(sys.argv[1])
expected = {"nixarchy-meetingai.db", "nixarchy-meetingai.db.key"}
with tarfile.open(fileobj=sys.stdin.buffer, mode="r|") as archive:
    for member in archive:
        if member.name not in expected or not member.isfile():
            raise ValueError("unexpected archive member")
        if member.name.endswith(".key") and member.size != 32:
            raise ValueError("invalid database key length")
        if member.size == 0:
            raise ValueError("empty archive member")
        with (destination / member.name).open("xb") as output:
            shutil.copyfileobj(archive.extractfile(member), output)
        expected.remove(member.name)
if expected:
    raise ValueError("archive is missing the database or its key")
while sys.stdin.buffer.read(64 * 1024):
    pass
' "$stage/nixarchy-meetingai" || exit 1
  trap - EXIT
  printf '%s\n' "$stage"
) || unset meetingai_stage
```

To verify the pair, start a temporary daemon with
`XDG_DATA_HOME=$meetingai_stage` and a distinct private `XDG_RUNTIME_DIR`
created with `mktemp -d`. Use the same variables for
`nixarchy-meetingai ctl session.list` and confirm a known transcript or search
result in that profile. If the daemon cannot open the database, keep the
existing profile. Stop the temporary daemon with `ctl quit` and wait for it
to exit before using the staged files. Check that
`$meetingai_stage/nixarchy-meetingai/nixarchy-meetingai.db-wal` is absent or empty.
If it is nonempty, cleanly reopen and stop the temporary daemon or extract
the archive again. Keep the staged directory private.

For an in-place restore, stop the normal daemon again. Move only its database,
key, and any matching WAL/SHM files into a private rollback directory on the
same filesystem. Move the verified staged database and key into their place.
Leave other files in the original directory, including the provider vault.
Start the daemon once both files are installed. If interrupted or verification
fails, keep the daemon stopped, set aside the replacement files, and restore
the complete original database and matching key with their original sidecars.

## Troubleshooting

```bash
systemctl --user status nixarchy-meetingai
journalctl --user -u nixarchy-meetingai -e
nixarchy-meetingai ctl providers.status
```

- **Overlay says the daemon is not running:** start the service with the
  first command above.
- **A provider is "not logged in":** run its sign-in command from the table.
- **No bar widget:** run the `omarchy plugin enable` step again.
- **Keys do nothing:** check the `pcall` line in `bindings.lua`.

## Development

```bash
devenv shell -- cargo test --workspace
devenv shell -- bash shell/tests/smoke.sh
nix build .#default
```

The shell tests run in a private, invisible sway session, so they never open
windows on your desktop; set `MEETINGAI_ON_DESKTOP=1` to watch one.
`tools/provider-probe.py` asks every provider one question through a
throwaway daemon. Design notes live in `intent/`, `spec/` and `plan/`.

### Continuous integration

`.github/workflows/ci.yml` runs on every push and pull request, with three
jobs that need only Nix:

| Job | Runs |
|---|---|
| `rust` | `cargo test --workspace` (with `CI=1`), clippy with `-D warnings`, rustfmt check, in `nix develop` |
| `nix` | `nix flake check -L`: the Home Manager module checks, the package and plugin builds, and the README options match |
| `shell` | `nix build .#checks.x86_64-linux.shell -L`: lint, smoke, smoke-real, keys, every `live-shots.sh` scenario at 100 % and 150 % with the geometry check, and contrast, in a headless sway |

Run the same things locally with `nix develop -c cargo test --workspace`,
`nix develop .#shell -c bash shell/tests/ci.sh` and `nix flake check`.
Requiring these checks on `main` is a follow-up once CI has been green for
two weeks.

## License and history

MIT (see `LICENSE`).

The project started from lennette (AGPL-3.0) by parazeeknova. Every line of
that code has since been rewritten clean-room (issue #3): `tools/origin-lines.sh`
counts no line by its authors, so the AGPL no longer applies and the code is
MIT. Releases before the rewrite remain under AGPL-3.0.
