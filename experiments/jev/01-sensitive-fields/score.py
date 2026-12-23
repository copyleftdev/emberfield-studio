"""Score predictions against labels. Usage: score.py LABELS PREDICTIONS [NAME].
Both files are `value<TAB>record`; a prediction is 1 or 0."""
import sys


def read(path):
    out = {}
    for line in open(path):
        value, record = line.rstrip("\n").split("\t", 1)
        out[record] = value
    return out


labels, predicted = read(sys.argv[1]), read(sys.argv[2])
name = sys.argv[3] if len(sys.argv) > 3 else sys.argv[2]
tp = fp = fn = tn = missing = 0
wrong = []
for record, label in labels.items():
    guess = predicted.get(record)
    if guess is None:
        missing += 1
        guess = "0" if label == "1" else "1"
    if label == "1" and guess == "1":
        tp += 1
    elif label == "1":
        fn += 1
        wrong.append("missed  " + record)
    elif guess == "1":
        fp += 1
        wrong.append("false   " + record)
    else:
        tn += 1
precision = tp / (tp + fp) if tp + fp else 0.0
recall = tp / (tp + fn) if tp + fn else 0.0
f1 = 2 * precision * recall / (precision + recall) if precision + recall else 0.0
print(f"{name}: n={len(labels)} tp={tp} fp={fp} fn={fn} tn={tn} unanswered={missing} "
      f"errors={fp + fn} precision={precision:.3f} recall={recall:.3f} f1={f1:.3f}")
if "-v" in sys.argv:
    print("\n".join(sorted(wrong)))
