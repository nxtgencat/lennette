# End-of-meeting item consolidation: eval (#122)

**Result: passes the amended targets.** Each standup shows at most 20
visible actions, and no action with a named owner is hidden or loses
its owner.

Measured on p620 on 2026-12-03 with `examples/items_eval` (plan step 6).
The model was `claude -p --model sonnet`, the provider and model used for notes.

## Method

**This is a reconstruction.** The stored items are already final, so the
eval treats every open, unlinked item as a candidate, as if the user had
edited nothing.

1. Dump the items with `nixarchy-meetingai ctl --agent items.list`.
2. Build the prompt with `items_eval --prompt`.
3. Send it to the model, one call per meeting.
4. Apply the reply with `items_eval --apply` to an in-memory database.

Dumps and replies stayed outside the repository; this file holds counts
only.

## Results

| Standup | Items | Actions before (owned) | Actions after | Visible | Mentioned | Skipped groups | Owner loss |
|---|---|---|---|---|---|---|---|
| `4c8c888f` (2026-11-26) | 80 | 42 (14) | 36 | 19 | 17 | 0 | 0 |
| `0ee5644e` (2026-12-01) | 66 | 36 (11) | 29 | 17 | 12 | 1 | 0 |
| `51f331ba` (2026-11-25) | 71 | 39 (9) | 30 | 19 | 11 | 5 | 0 |
| `c523082b` (2026-11-27) | 71 | 39 (16) | 29 | 19 | 10 | 0 | 0 |

"Owner loss" counts original owned actions whose survivor is not a
visible action or decision with the same owner. The survivor is either
the item itself or the item it was merged into.

## First run and the amendment

The first run used the approved targets: at most 15 visible actions, and
model-chosen `minor`. It failed both.
- The model hid 5 owned actions in `4c8c888f` and 5 in `c523082b`. These
  were real tasks with named people.
- `0ee5644e` and `51f331ba` showed 17 and 19 visible actions.

Each standup has 13–15 owned actions after merging, so a cap of 15 could
only be met by hiding owned tasks.

The owner then amended the spec:
- an owned action is never minor, enforced in `apply_consolidation`;
- the target is at most 20 visible actions.

The table above is the same four model replies applied under the
amended rule.

## Reading

- **Merging works.** It removes 6–9 actions per standup, and some
  actions are folded into the decisions that restate them.
- **Name spelling limits merging.** Owners are spelled differently across
  chunks (one person under two spellings), so the conflicting-owner rule
  correctly refuses some merges. The glossary in #123 should allow more
  merges.
- **Skipped groups were all rule refusals.** No reply failed to parse,
  and nothing was half-applied.
