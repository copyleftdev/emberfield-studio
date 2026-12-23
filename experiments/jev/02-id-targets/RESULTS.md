# Jev experiment 02, result: Jev did not beat name matching

Run 2026-12-23 against `PREREG.md` and its amendment. Everything in `FROZEN.sha256` still
matches; the held-out side was run once.

## Held-out result

284 string fields from 160 Stripe schemas the development side never saw: 142 that the
Stripe description marks as another object's ID, 142 plain strings. 65 collections to choose
from, or `none`.

| Arm | Errors | Links found (of 142) | Wrong links | Missed |
|-----|--------|----------------------|-------------|--------|
| Rule: name matching (`rule.py`) | 41 | 105 | 7 | 34 |
| A. Jev alone (wording `v1`, p ≥ 0.25) | 39 | 118 | 24 | 15 |
| B. Rule, then Jev where the rule says `none` (`v2`, p ≥ 0.50) | 39 | 107 | 7 | 32 |

- **Arm A:** G1 FAIL (right where the rule is wrong on 20 fields, wrong where it is right on
  18; exact McNemar p = 0.87). G2 FAIL: 24 wrong links against the rule's 7.
- **Arm B:** G1 FAIL (2 fields gained, none lost; p = 0.50). G2 PASS: no wrong link added.

By the plan, the feature is not built on Jev.

## What the numbers say

- Jev alone finds more links (118 against 105) and pays for them with three times the wrong
  links. For this feature a wrong link is the worse error, so that trade is the wrong way.
- Asked only where the rule finds nothing, and held to a wording that adds no wrong links, Jev
  adds 2 links in 284 fields. That is safe and too small to be worth a network call per field.
- What the rule misses, nothing in the name says: `on_behalf_of` and `destination` (an
  account), `front`, `back` and `logo` (a file). Jev does not reliably know these either from a
  name and a list of 65 collections.
- Name matching alone finds 74% of the marked ID fields with 7 wrong links, and several of
  those 7 are fields a person would call IDs that Stripe happens not to mark
  (`payment_intent_id`). That makes the rule a fair candidate to build without Jev: it needs
  no key and no call. Not a gate here; a finding.

## Development side, for the record

328 fields. Rule 39 errors. Jev alone: 51 errors under `v1`, 62 under `v2`. Rule then Jev: 33
errors with 17 wrong links under `v1`, 34 errors with 6 wrong links under `v2`. Two wordings
were tried, no more.

## Cost

1,224 calls to Jev (656 development, 568 held-out), model `jev-1.14.0`, no refusals, about 6
seconds a run. Each call carried 66 options (about 5 kB), far longer than the short records
gavel's rate of $0.05 per 1,000 was measured on, so that rate does not transfer. Counted by
bytes sent, the request is roughly 50 times a short record's, which would put the run at about
$3 at most. This is an estimate; the bill is the figure.

## Limits

- One API's naming. Stripe names a field for its target (`customer`), which is the easy case
  for name matching. A database that names fields loosely would be harder for the rule, and
  this run says nothing about whether Jev would then pull ahead.
- Stripe leaves some real ID fields unmarked, so a few "wrong links" of both arms are right.
- Arm B was added after seeing the development side. It was written down before the held-out
  run, but it is one more look at the data than the plan started with.

## After the run: the rule's last step, taken out for the app

Walking the sample database with the rule built in showed a wrong link the held-out side did
not have: a field called `name` linked to a collection called `edge_names`. The cause is the
rule's last step (a field that is the tail of exactly one collection's name). Common words
such as `name`, `status` and `type` are tails of many real collection names.

`rule_no_tail.py` is the rule without that step. Scored on the same held-out side, after the
fact and so not a gated result: see the table below. The app uses this version.

| Rule | Errors | Links found (of 142) | Wrong links |
|------|--------|----------------------|-------------|
| As frozen | 41 | 105 | 7 |
| Without the last step | 45 | 101 | 7 |
