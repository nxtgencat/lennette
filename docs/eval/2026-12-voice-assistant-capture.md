# Voice assistant in system-audio capture (2026-12-03)

Read-only measurement for #125 step 7, on p620. No audio was recorded; only
PipeWire graph metadata (`pw-dump`) was read.

## Method

- Effective capture sink: `output_device` is not set in the daemon settings,
  so `SystemAudio::start` (`src/audio/capture/system_audio.rs:165`) records
  the monitor of the default sink (`pactl get-default-sink`).
- While the owner made the assistant speak, `pw-dump` was sampled every
  0.5 s for 60 s, listing every `Stream/Output/Audio` node, its state and
  the sink it is linked to.

## Result

| | Value |
|---|---|
| Default sink | the USB speakers (`alsa_output.usb-…analog-stereo`) |
| Assistant node | `node.name` `Nixi`, `application.name` `Nixi` |
| Process / role | `WebKitWebProcess`, `media.role` `webaudio` |
| Media class | `Stream/Output/Audio` |
| Streams opened | 1 |
| Plays to | the default sink |
| Is that the captured sink? | **yes** |
| Node state | `running` throughout, also while idle |

So the assistant's speech reaches the sink monitor that MeetingAI records,
and is transcribed as "them".

## Which follow-up the measurement supports

1. **Per-node capture, leaving out the assistant's node:** supported. The
   assistant is one stream with a stable `application.name`.
2. **Route the assistant to its own sink:** supported, but needs a
   PipeWire rule in the user's own audio config.
3. **Drop "them" lines while the assistant speaks:** not supported. The node
   is `running` even when silent, so its state is no speaking signal.

Follow-up: #141.
