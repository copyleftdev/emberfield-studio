# Jev experiment 01, result: Jev did not beat the rule

Run 2026-12-23 against the plan in `PREREG.md`. The rule, the question and the threshold were
frozen first (`FROZEN.sha256`, all six hashes still match) and the held-out set was run once.

## Held-out result

300 field names from public Stripe and GitHub API descriptions. Two blind labellers agreed on
298 (99.3%, kappa 0.968); 35 of those are sensitive.

| Arm | Errors | False alarms | Missed | Precision | Recall | F1 |
|-----|--------|--------------|--------|-----------|--------|----|
| Rule (`rule.py`) | 16 | 5 | 11 | 0.828 | 0.686 | 0.750 |
| Jev (Noul, p ≥ 0.70) | 15 | 10 | 5 | 0.750 | 0.857 | 0.800 |

The arms differ on 21 fields: Jev alone is right on 11, the rule alone on 10. Exact McNemar
p = 1.00.

- **G1, better: FAIL.** One error fewer is no difference.
- **G2, no less safe: PASS.** Jev missed 5 sensitive fields, the rule 11.

By the plan, Jev is not built into the redaction setting.

## What the numbers say

- The two fail in different ways. The rule misses what has no telltale word: `commit.author`,
  `invoice.customer_name` (it wants `name` alone), `deploy-key.added_by`. Jev catches those and
  raises alarms on containers that are near money or people: `payment_method.sepa_debit`,
  `card.exp_year`, `card.fingerprint`.
- Every sensitive field Jev missed, the rule missed too (`issue.assignees`, `repository.owner`,
  `account.individual` and two more). So "the rule or Jev" would miss the same 5 as Jev alone
  and raise 15 alarms. Worked out after the run; not a gate.
- Neither is good enough to hide fields by itself. The rule, which was perfect on the names
  it was written from, found 69% of the sensitive fields in names it had not seen. The switch
  that keeps every value out of the log stays as the only setting.

## Development set, for the record

273 fields of the sample database. Rule: 0 errors (it was written from them). Jev: 2 false
alarms, 0 missed, F1 0.963 at the threshold 0.70 chosen there. One question wording was tried;
it was not tuned further.

## Cost

573 calls to Jev (273 development, 300 held-out), model `jev-1.14.0`, no refusals, about 5
seconds a run. At gavel's measured rate of about $0.05 per 1,000 short records that is about
$0.03; this is an estimate from that rate, not a figure from a bill.

## Limits

- Labels are from Claude and two Claude agents. Several of Jev's "false alarms" are arguable
  under the definition (`sepa_debit` holds bank details), and the labellers resolved them one
  way. People who own such data might label them the other way.
- One model version, one wording, names only.
- 35 sensitive fields: a difference of a few fields either way would not show.

## Files

`dev.records`, `dev.labels.tsv`, `heldout.records`, `heldout.labels.A.tsv`, `heldout.labels.B.tsv`:
the data. `rule.py`, `question.txt`, `yes.txt`, `no.txt`, `threshold.txt`: the arms.
`*.receipt*.tsv` and `*.cache`: every answer Jev gave, by request hash, so `jif --replay`
reproduces the run with no key and no network. `evaluate.py` prints `RESULT.txt`.
