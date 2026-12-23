# Jev experiment 02: which collection does a string ID point into?

Written 2026-12-23, before any Jev call for this experiment.

## The use

A string field such as `customerId` often holds the ID of a document in another collection.
If Emberfield knew which collection, the cell could offer to open that document, as a
reference cell does. A wrong link is worse than no link: it opens the wrong document or none.

## The task

Given a collection name, a field name, and the list of collections in the database, name the
collection the field's value is an ID in, or `none`.

## Ground truth

The public Stripe API description (`SOURCES.sha256`). It marks every field that holds another
object's ID with `x-expansionResources`, naming the object type or types. Nobody here labels
anything.

- **Positive:** a top-level property of any schema that carries the mark. Its targets are the
  marked types, with `deleted_x` counted as `x`. An answer is right if it is one of them.
- **Negative:** a top-level string property (no enum) with no mark, whose name carries the
  mark nowhere in the description. Its right answer is `none`. The name filter is there because
  Stripe leaves some true ID fields unmarked (`customer` as a plain string in places); those
  would be wrong labels.
- **The collections:** every type that is a target anywhere in the description, `deleted_`
  ones left out. This is the same list for every record and stands for "the collections in the
  database"; it is an input, as it would be in the app.

## Split

By the SHA-256 of the *source schema's name*: first byte even is development, odd is held-out.
So no schema's fields are on both sides. Field names do repeat across schemas (`customer` is
everywhere), as they do in real databases. Each side: all its positives, and as many negatives,
taken in order of the SHA-256 of the record.

## Arms

- **Rule** (`rule.py`): name matching with no vocabulary of its own. Drop an `id` ending; a
  field that is a collection's name, or its plural or singular, points there; otherwise the
  longest collection name the field ends with; otherwise `none`. It may be adjusted on the
  development side only, and only in ways that would apply to any database (no Stripe words).
- **Jev** (`jif --choice`, one option per collection plus `none`, model `jev-1.14.0`), with the
  question in `question.txt`. An answer whose probability is under `threshold.txt` becomes
  `none`. Wording and threshold are chosen on the development side for fewest errors (0.5 on a
  tie).

`FROZEN.sha256` covers rule, question, options, threshold and the held-out records before the
one held-out run.

## Gates

- **G1, better:** Jev makes fewer errors than the rule on the held-out side, and the exact
  two-sided McNemar test on the fields where they differ gives p < 0.05 [T].
- **G2, no more wrong links:** Jev names a wrong collection (any answer other than `none` that
  is not a target) no more often than the rule does.

A refused or unanswered record counts as a Jev error. Both gates must pass for the feature to
be built. Reported as well: links found, wrong links, missed links, calls, estimated cost.

## Known limits, stated now

- One API's naming style. Stripe writes `customer`, not `customerId`; the rule handles both.
- Negatives are filtered by name, which makes them easier for both arms.
- 61-odd options in one call is a longer request than gavel's cost figure was measured on.

## Amendment, 2026-12-23, after the development runs and before any held-out call

Two wordings were tried on the development side (328 fields; the rule makes 39 errors, 6 of
them wrong links):

| Wording | Jev alone, best threshold | Rule first, Jev where the rule says `none` |
|---------|---------------------------|---------------------------------------------|
| `v1` | 51 errors, 25 wrong links (at 0.25) | 33 errors, 17 wrong links (at 0.40) |
| `v2` | 62 errors, 6 wrong links (at 0.40) | 34 errors, 6 wrong links (at 0.50) |

Jev alone is behind the rule under both. What the development side suggests instead is asking
Jev only where the rule finds nothing. That arm was not in the plan above, so it is added here,
before the held-out side is touched:

- **Arm A, Jev alone:** wording `v1`, threshold 0.25, chosen as the plan said (fewest errors).
- **Arm B, rule then Jev** (`hybrid.py`): the rule's answer stands; where it says `none`, Jev's
  answer is taken at or above the threshold. Chosen among settings with no more wrong links
  than the rule on the development side, fewest errors: wording `v2`, threshold 0.50.

Each arm is judged against the rule by G1 and G2 as written. With two comparisons, G1 needs
p < 0.025 each (Bonferroni on the 0.05 above) [T]. For arm B, G2 means Jev may add no wrong
link at all, since the rule's own answers stand.

Said now: on the development side arm B gained 5 fields. A gain that small cannot reach
p < 0.025, so arm B passes G1 only if it does better on the held-out side than it did here.
