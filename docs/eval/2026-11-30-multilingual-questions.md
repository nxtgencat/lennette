# Multilingual Questions mode evaluation (#87)

The Polish candidate met the numeric thresholds on the original held-out
fixture, answering 16 of 30 questions versus 5 of 30 at baseline. Review
found that the fixture's opening phrases overlapped with development data.
The candidate then answered 4 of 6 added Polish statements that should
have been skipped. Those controls ruled out releasing the trigger. This
change ships the evaluation and regression tests.

## Provenance

- **Fixture:** [`tests/fixtures/multilingual-questions.json`](../../tests/fixtures/multilingual-questions.json) (UTF-8, original scripted meeting utterances; no personal call text).
- **Audio & run logs:** Kept in the disposable MicroVM guest only (`~/.cache/meetingai-eval/` or guest-local XDG paths); never committed.
- **Fixture counts:**
  - `pl`: `dev` 30 questions / 30 negatives; `held_out` 30 questions / 30 negatives (120 total)
  - `en` (control): `dev` 15 questions / 15 negatives; `held_out` 15 questions / 15 negatives (60 total)
  - `mixed` (Polish-English control): `dev` 15 questions / 15 negatives; `held_out` 15 questions / 15 negatives (60 total)
  - **Categories:** `question_punct`, `question_no_punct`, `request_no_punct`, `filler_opener_question`, `statement_similar`, `short_reply`, `command_or_status`
- **Spec & Plan:** [`spec/2026-11-30-87-measure-multilingual-questions.md`](../../spec/2026-11-30-87-measure-multilingual-questions.md), [`plan/2026-11-30-87-measure-multilingual-questions.md`](../../plan/2026-11-30-87-measure-multilingual-questions.md)

## Held-out gate criteria (step 3)

A deterministic locale-aware extension qualifies only if all of the following hold on `held_out`:

1. Recall improves by **>= 10 percentage points** where baseline misses justify it.
2. At most **1 added false answer per 30 negatives**.
3. **No new `en` control failures** (recall or false answers).
4. Unknown locale, mode gating (`Off`, `TeamMeeting`, `Interviewer`), remote-channel gating (`channel == 1`), and pacing remain unchanged.

If the gate fails, publish measurement-only results and do not ship a detector change.

## Text-only baseline

The preliminary run called the existing Rust `is_question` predicate on
each frozen fixture string. It did not exercise speech recognition, answer
pacing, or the provider. It establishes the text-only baseline for the next
guest run.

| Split | Locale | Correct triggers | False triggers | Missed triggers | Correct negatives |
|---|---|---:|---:|---:|---:|
| Development | Polish | 5 | 0 | 25 | 30 |
| Development | English | 15 | 3 | 0 | 12 |
| Development | Mixed | 3 | 0 | 12 | 15 |
| Held out | Polish | 5 | 0 | 25 | 30 |
| Held out | English | 15 | 4 | 0 | 11 |
| Held out | Mixed | 3 | 0 | 12 | 15 |

The Polish held-out recall was 16.7%. The fixture deliberately includes
punctuation-free questions, so that number describes this set and does not
estimate the failure rate on real calls.

## Daemon socket benchmark

The baseline ran in a disposable shell guest and the final Polish candidate ran in a disposable desktop guest. Both used the same loopback fake provider and remote Questions mode. The Polish extension checks the start of a complete turn to limit additional false answers.

| Run | Split | Locale | Samples (Q / N) | Recall | False answers | Precision | Turn-end → answer-start (median / p95 ms) |
|---|---|---|---|---|---|---|---|
| Baseline | `dev` | `pl` | 30 / 30 | 5/30 | 0 | 100% | 425.2 / 475.8 |
| Baseline | `dev` | `en` | 15 / 15 | 15/15 | 3 | 83.3% | 420.4 / 429.8 |
| Baseline | `dev` | `mixed` | 15 / 15 | 3/15 | 0 | 100% | 420.7 / 422.3 |
| Baseline | `held_out` | `pl` | 30 / 30 | 5/30 | 0 | 100% | 414.6 / 417.7 |
| Baseline | `held_out` | `en` | 15 / 15 | 15/15 | 4 | 78.9% | 420.8 / 429.5 |
| Baseline | `held_out` | `mixed` | 15 / 15 | 3/15 | 0 | 100% | 424.3 / 425.2 |
| Polish selected | `dev` | `pl` | 30 / 30 | 18/30 | 0 | 100% | 427.4 / 487.6 |
| Polish selected | `held_out` | `pl` | 30 / 30 | 16/30 | 0 | 100% | 424.5 / 433.3 |

Paired latency uses the same answered Polish turns in both runs. All timings
below are median / p95 in milliseconds from turn end.

| Split | Paired turns | Baseline answer start | Polish answer start | Baseline first text delta | Polish first text delta |
|---|---|---|---|---|---|
| dev | 5 | 425.2 / 475.8 | 429.1 / 487.6 | 426.1 / 483.3 | 430.2 / 494.7 |
| held-out | 5 | 414.6 / 417.7 | 416.0 / 424.6 | 415.6 / 418.6 | 417.0 / 425.5 |

## Additional Polish false-answer controls

The first held-out split reused several development-set opening patterns
and its negatives rarely resembled those patterns. An independent review
identified this gap. Six original, easily confused statements were exercised
through the same loopback socket harness using the explicit Polish spoken
locale. The candidate answered four. The list and expected behavior are
in `polish_question_negative_controls`. The candidate implementation can
be reproduced from [the prototype commit](https://github.com/olafkfreund/nixarchy-meetingai/commit/298d4f6). The starting fixture's recall gains
describe these scripted patterns, and the paired timing includes a
guest-type difference.

## PipeWire speech replay (guest)

| Locale | Input provenance | Speech route | Automatic answers emitted | Notes |
|---|---|---|---|---|
| Polish baseline | A scripted question synthesized with eSpeak NG | Parakeet local | 1 | 4,698 ms from playback to final transcript |
| Polish selected | The same WAV through virtual PipeWire | Parakeet local | 1 | 4,569 ms from playback to final transcript |
| Polish transport check | The same WAV through virtual PipeWire | Loopback compatible fixture | 1 | Verified the Polish audio request and answer path |

Parakeet altered part of the scripted wording and retained the question
mark. This single replay checks the app wiring. The punctuation-free
fixture cases measure the behavior change. Norwegian provider measurements
remain under #78.

## Mode, channel & pacing checks

- Questions mode answered a remote question and skipped the same channel's
  statement and the microphone question.
- Off and Team Meeting produced no automatic answer in the socket test.
- The unit test verified Interviewer still processes candidate turns with
  automatic answers off. It also checked Polish mode and microphone routing.
- With the spoken language unset, baseline and candidate made the same
  answer/skip decision for each of the 240 cases. The four existing English
  false answers on the held-out split were unchanged.
