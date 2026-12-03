# Glossary for names and terms: eval (#123)

**Result: mixed.** The glossary puts owners into one listed spelling,
never invented an owner, and made no wrong assignment. It does not unify
spellings that are far from the listed name, and the "dropped owners"
target is missed by design (see Reading).

Measured on p620 on 2026-12-03 with `examples/glossary_eval` (plan
step 5). The model was `claude -p --model sonnet` with the production
flags: no tools, no session persistence and hooks disabled.

## Method

- **Inputs:** the four standups from the #122 eval.
  - Lines came from `ctl --agent transcript.get`, paged.
  - Attendees came from `gog calendar raw` for each standup's calendar
    event, put through the attendee rules.
  - There were no corrections: no line in these meetings was edited.
  - Profile terms were left empty.
- **Two arms per meeting:**
  - *without* the glossary: an empty block, owners through `grounded`;
  - *with* the glossary: the block, owners through `canonical_owner`.
- **For each arm:**
  1. One team-chunk prompt per slice, each sent to the model.
  2. The replies scored.
  3. #122 consolidation run on the resulting items.
- **Privacy:** dumps, replies and the hand labels stayed outside the
  repository. This file holds counts and meeting-id prefixes only.
- **Limit:** the tool cuts slices from the lines in spoken order.
  Production cuts them in arrival order, so the boundaries can differ
  slightly.

## Results

| Standup | Listed names | Owned items (without → with) | Distinct owners (without → with) | Owners neither spoken nor listed | Owners changed / wrong | Model owners refused |
|---|---|---|---|---|---|---|
| `0ee5644e` (2026-12-01) | 0 (event has no attendees) | 2 → 2 | 2 → 2 | 0 | 0 / 0 | 0 |
| `c523082b` (2026-11-27) | 10 | 10 → 9 | 6 → 6 | 0 | 5 / 0 | 0 |
| `4c8c888f` (2026-11-26) | 10 | 2 → 3 | 2 → 2 | 0 | 0 / 0 | 4 |
| `51f331ba` (2026-11-25) | 10 | 4 → 3 | 4 → 2 | 0 | 2 / 0 | 2 |

**#122 consolidation (without → with):**

| Standup | Merged | Refused for conflicting owners | Other refusals | Visible actions |
|---|---|---|---|---|
| `0ee5644e` | 5 → 5 | 0 → 0 | 1 → 0 | 15 → 13 |
| `c523082b` | 9 → 7 | 0 → 0 | 0 → 0 | 15 → 17 |
| `4c8c888f` | 5 → 5 | 0 → 0 | 0 → 0 | 12 → 15 |
| `51f331ba` | 3 → 4 | 0 → 0 | 0 → 1 | 13 → 10 |

## Targets

| Target | Result |
|---|---|
| One spelling per listed attendee who is an owner | **Met for the listed spelling:** every name reached through `canonical_owner` came from a single model spelling. **Not met overall:** in one standup, two spellings that are not on the list stay as spoken. They may or may not be the listed person. |
| Zero owners neither spoken nor listed | **Met** (0 in every arm) |
| Zero wrong assignments (hand-labelled) | **Met:** 7 changed owners, all correct. Each was a first name expanded to the only listed person with that first name. |
| Dropped owners no higher than without | **Missed:** 6 refusals with the glossary against 0 without. |

## Reading

- **Expansion works and is safe.** Spoken first names became the one
  listed full name. A misheard name within edit distance 2 was kept as
  the listed person. No owner was invented and none was swapped.
- **Refusals are guesses, not lost owners.**
  - With the attendee list in the prompt, the model sometimes named a
    listed person as the owner of a line where that person is only
    misheard beyond the near-spelling limit, or only addressed as "you".
  - The source line held no evidence, so `canonical_owner` refused.
  - Without the list, the model gave those items no owner at all.
  - So the stored result is "no owner" in both arms. The target as
    worded counts those refusals; the stored owners did not get worse.
- **Far variants need corrections.** A spelling more than two edits from
  the listed name is kept as spoken, as the rule requires.
  - These meetings have no transcript corrections, so the correction
    route was not exercised.
  - One edit in the transcript ("heard X" → "Y") makes that variant map
    to the listed name in later meetings.
- **No owner conflicts arose in either arm.** This fresh extraction
  produced few owners, so #122's conflicting-owner rule never fired. The
  run cannot show a merge gain. The visible-action differences come from
  model variance between the two extraction runs.
- **One event had no attendees.** Its standup ran exactly as before.
