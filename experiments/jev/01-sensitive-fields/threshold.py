"""Turn `p<TAB>record` into `1|0<TAB>record` at a threshold, or with `--best LABELS` print the
threshold with the best F1 against the labels (ties: the one nearest 0.5)."""
import sys


def rows(path):
    return [line.rstrip("\n").split("\t", 1) for line in open(path)]


def f1_at(scored, labels, cut):
    tp = sum(1 for p, r in scored if float(p) >= cut and labels[r] == "1")
    fp = sum(1 for p, r in scored if float(p) >= cut and labels[r] == "0")
    fn = sum(1 for p, r in scored if float(p) < cut and labels[r] == "1")
    return 2 * tp / (2 * tp + fp + fn) if tp else 0.0


if sys.argv[1] == "--best":
    labels = {record: value for value, record in rows(sys.argv[2])}
    scored = rows(sys.argv[3])
    cuts = [n / 100 for n in range(5, 100, 5)]
    best = max(cuts, key=lambda cut: (round(f1_at(scored, labels, cut), 6), -abs(cut - 0.5)))
    for cut in cuts:
        print(f"{cut:.2f} f1={f1_at(scored, labels, cut):.3f}", file=sys.stderr)
    print(f"{best:.2f}")
else:
    cut = float(sys.argv[1])
    for p, record in rows(sys.argv[2]):
        print(f"{1 if float(p) >= cut else 0}\t{record}")
