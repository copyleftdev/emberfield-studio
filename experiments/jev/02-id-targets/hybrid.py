"""Rule first, Jev second: the rule's answer stands; where the rule says `none`, Jev's answer
is taken if its probability is at least the threshold. Usage: hybrid.py RULE JEV THRESHOLD, or
hybrid.py --best TRUTH RULE JEV."""
import sys

from score import read, tally
from threshold import rows


def merge(rule, scored, cut):
    out = dict(rule)
    for p, answer, record in scored:
        if out.get(record) == "none" and float(p) >= cut:
            out[record] = answer
    return out


if sys.argv[1] == "--best":
    truth, rule, scored = read(sys.argv[2]), read(sys.argv[3]), rows(sys.argv[4])
    cuts = [n / 100 for n in range(0, 100, 5)]
    errors = {}
    for cut in cuts:
        found, wrong, false, missed, unanswered, _ = tally(truth, merge(rule, scored, cut))
        errors[cut] = wrong + false + missed + unanswered
        print(f"{cut:.2f} errors={errors[cut]} wrong links={wrong + false} missed={missed}", file=sys.stderr)
    print(f"{min(cuts, key=lambda cut: (errors[cut], abs(cut - 0.5))):.2f}")
else:
    for record, answer in merge(read(sys.argv[1]), rows(sys.argv[2]), float(sys.argv[3])).items():
        print(f"{answer}\t{record}")
