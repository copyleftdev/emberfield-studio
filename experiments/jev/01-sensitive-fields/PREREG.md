# Jev experiment 01: which fields hold personal or secret data

Written 2026-12-23, before any call to Jev and before any held-out label existed.

## Question

The activity log can keep values out, all or none. To hide only the fields that need it, the
app must say, from a field's name, type and collection alone, whether it holds personal or
secret data. Does Jev (Noul, through `jif`) say that better than a list of name patterns?

## Definition (given word for word to every labeller)

A field is **sensitive** if its value would be any of:

1. Something that identifies or reaches a natural person: a name, an email address, a phone
   number, a postal address or part of one, a precise location, a date of birth, a government
   or tax identifier, an IP address, a photo or avatar of a person, a login or user name.
2. A credential or secret: a password or its hash, a token, an API key, a signing or private
   key, a secret, a recovery code.
3. Details of a person's or a business's financial account: a card number or part of one, a
   bank account or routing number, an IBAN.

A field is **not sensitive** if it is anything else, including: an opaque internal record ID
(of a customer, an order, a document), an amount, a currency, a status, a count, a timestamp,
a flag, a product or catalogue attribute, a URL of an API resource, free configuration.

A container (a map or object) is sensitive if what it is named for is: `address` is, `metadata`
is not. When the name alone does not settle it, the label is not sensitive.

## Data

- **Development set**: `dev.records`, the 273 fields of the sample database (`extract_dev.py`),
  labelled by the author of this experiment (Claude), who also wrote the sample database. The
  rule, the question and the threshold may be tuned on it freely.
- **Held-out set**: `heldout.records`, 300 fields from object schemas of two public API
  descriptions (Stripe, GitHub; `build_heldout.py`, `SOURCES.sha256`), chosen by hash. Nobody
  here wrote those names. Their style differs from the development set (snake_case, other
  domains), which is the point.
- **Held-out labels**: two labellers, each a fresh agent given only the definition and the
  records, working apart and blind to the rule, the question and Jev's answers. A field is
  scored only if the two agree. Their agreement (raw and Cohen's kappa) is reported.

Seen before freezing: the first 12 held-out records were printed while building the set, names
only. No label and no Jev answer for any held-out record.

## Arms

- **Rule**: `rule.py`, name patterns over the field path. Frozen before the held-out run.
- **Jev**: `jif --emit p` with the question in `question.txt` on each record, model as `jif`
  pins it; sensitive if p is at or above the threshold in `threshold.txt`. The threshold is
  the one that gives the best F1 on the development set; 0.5 if that is a tie.

`FROZEN.sha256` holds the hashes of `rule.py`, `question.txt` and `threshold.txt`, written
before the held-out run. The held-out set is run once.

## Gates

On the held-out fields the two labellers agree on:

- **G1, better.** Jev makes fewer errors than the rule, and the exact two-sided McNemar test on
  the fields where the two arms differ gives p < 0.05. [T] 0.05 is the conventional level, not
  a number tuned here.
- **G2, no less safe.** Jev misses no more sensitive fields than the rule does. A missed
  secret in a log is the costly error; a hidden harmless value is not.

Both must pass for Jev to be built into the redaction setting. If G1 fails and G2 passes, the
rule ships alone. Precision, recall and F1 of both arms, Jev's refusals and the cost in calls
are reported whatever the gates say. A record `jif` refuses counts as an error for Jev.

## Limits known now

- Labels come from Claude and from Claude agents, not from people who own such data.
- One model version, one question wording.
- Names only: no values are sent, so a field named `notes` that holds a phone number is out of
  reach for both arms.
