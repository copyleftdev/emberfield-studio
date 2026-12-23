"""Score answers against the truth. Usage: score.py TRUTH ANSWERS NAME [-v]."""
import sys


def read(path):
    return dict(reversed(line.rstrip("\n").split("\t", 1)) for line in open(path))


def tally(truth, answers):
    found = wrong = missed = false = unanswered = 0
    bad = []
    for record, targets in truth.items():
        targets = targets.split("|")
        guess = answers.get(record)
        if guess is None:
            unanswered += 1
            bad.append(f"unanswered  {record}")
        elif guess in targets:
            found += targets != ["none"]
        elif guess == "none":
            missed += 1
            bad.append(f"missed      want {'|'.join(targets)}  {record}")
        else:
            wrong += targets != ["none"]
            false += targets == ["none"]
            bad.append(f"wrong link  {guess}, want {'|'.join(targets)}  {record}")
    return found, wrong, false, missed, unanswered, bad


if __name__ == "__main__":
    truth, answers = read(sys.argv[1]), read(sys.argv[2])
    found, wrong, false, missed, unanswered, bad = tally(truth, answers)
    print(f"{sys.argv[3]}: n={len(truth)} errors={wrong + false + missed + unanswered} links found={found} "
          f"wrong links={wrong + false} (on a real ID {wrong}, on a plain string {false}) "
          f"missed={missed} unanswered={unanswered}")
    if "-v" in sys.argv:
        print("\n".join(sorted(bad)))
