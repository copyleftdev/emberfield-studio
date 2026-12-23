"""The held-out result: labeller agreement, both arms on the agreed fields, and the gates."""
import math
import sys


def read(path):
    return dict(reversed(line.rstrip("\n").split("\t", 1)) for line in open(path))


a, b = read("heldout.labels.A.tsv"), read("heldout.labels.B.tsv")
rule, jev = read("heldout.rule.tsv"), read("heldout.jev.pred")
records = [line.rstrip("\n") for line in open("heldout.records")]
assert set(a) == set(b) == set(records), "a labeller changed a record"

both = sum(1 for r in records if a[r] == b[r])
pa, pb = sum(v == "1" for v in a.values()) / len(a), sum(v == "1" for v in b.values()) / len(b)
chance = pa * pb + (1 - pa) * (1 - pb)
kappa = (both / len(records) - chance) / (1 - chance)
print(f"labellers: {len(records)} fields, agree on {both} ({both / len(records):.1%}), kappa {kappa:.3f}")
agreed = [r for r in records if a[r] == b[r]]
print(f"scored on the {len(agreed)} agreed fields, {sum(a[r] == '1' for r in agreed)} of them sensitive")


def arm(name, predicted):
    tp = fp = fn = unanswered = 0
    for r in agreed:
        guess = predicted.get(r)
        if guess is None:
            unanswered += 1
            guess = "0" if a[r] == "1" else "1"
        tp += guess == "1" and a[r] == "1"
        fp += guess == "1" and a[r] == "0"
        fn += guess == "0" and a[r] == "1"
    precision = tp / (tp + fp) if tp + fp else 0.0
    recall = tp / (tp + fn) if tp + fn else 0.0
    f1 = 2 * tp / (2 * tp + fp + fn) if tp else 0.0
    print(f"{name}: errors {fp + fn} (false alarms {fp}, missed {fn}, unanswered {unanswered}) "
          f"precision {precision:.3f} recall {recall:.3f} F1 {f1:.3f}")
    return fp + fn, fn


def right(predicted, r):
    return predicted.get(r) == a[r]


rule_errors, rule_missed = arm("rule", rule)
jev_errors, jev_missed = arm("jev ", jev)
only_jev = sum(1 for r in agreed if right(jev, r) and not right(rule, r))
only_rule = sum(1 for r in agreed if right(rule, r) and not right(jev, r))
n, k = only_jev + only_rule, min(only_jev, only_rule)
p = min(1.0, 2 * sum(math.comb(n, i) for i in range(k + 1)) / 2 ** n) if n else 1.0
print(f"differ on {n}: only Jev right {only_jev}, only the rule right {only_rule}; exact McNemar p = {p:.4f}")
g1 = jev_errors < rule_errors and p < 0.05
g2 = jev_missed <= rule_missed
print(f"G1 better: {'PASS' if g1 else 'FAIL'}   G2 no less safe: {'PASS' if g2 else 'FAIL'}")
if "-v" in sys.argv:
    for r in agreed:
        if not right(rule, r) or not right(jev, r):
            print(f"  label {a[r]}  rule {rule.get(r)}  jev {jev.get(r, '-')}  {r}")
