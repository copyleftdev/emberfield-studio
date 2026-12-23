"""The held-out result: each arm against the rule, and the gates."""
import math

from score import read, tally

truth = read("heldout.truth.tsv")
rule = read("heldout.rule.tsv")


def right(answers, record):
    return answers.get(record) in truth[record].split("|")


def line(name, answers):
    found, wrong, false, missed, unanswered, _ = tally(truth, answers)
    errors = wrong + false + missed + unanswered
    print(f"{name}: errors {errors}, links found {found} of {sum(t != 'none' for t in truth.values())}, "
          f"wrong links {wrong + false}, missed {missed}, unanswered {unanswered}")
    return errors, wrong + false


print(f"{len(truth)} held-out fields")
rule_errors, rule_wrong = line("rule ", rule)
for name, path in (("arm A, Jev alone    ", "heldout.armA.tsv"), ("arm B, rule then Jev", "heldout.armB.tsv")):
    answers = read(path)
    errors, wrong = line(name, answers)
    gain = sum(1 for r in truth if right(answers, r) and not right(rule, r))
    loss = sum(1 for r in truth if right(rule, r) and not right(answers, r))
    n, k = gain + loss, min(gain, loss)
    p = min(1.0, 2 * sum(math.comb(n, i) for i in range(k + 1)) / 2 ** n) if n else 1.0
    g1 = errors < rule_errors and p < 0.025
    print(f"  right where the rule is wrong {gain}, wrong where the rule is right {loss}, exact McNemar p = {p:.4f}")
    print(f"  G1 better: {'PASS' if g1 else 'FAIL'}   G2 no more wrong links: {'PASS' if wrong <= rule_wrong else 'FAIL'}")
