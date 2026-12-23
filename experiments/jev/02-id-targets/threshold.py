"""Turn jif's `p<TAB>answer<TAB>record` into `answer<TAB>record`, an answer under the threshold
becoming `none`. With `--best TRUTH FILE`, print the threshold with the fewest errors (ties: the
one nearest 0.5)."""
import sys

from score import read, tally


def rows(path):
    return [line.rstrip("\n").split("\t", 2) for line in open(path)]


def cut_at(scored, cut):
    return {record: (answer if float(p) >= cut else "none") for p, answer, record in scored}


def main():
    if sys.argv[1] == "--best":
        truth, scored = read(sys.argv[2]), rows(sys.argv[3])
        cuts = [n / 100 for n in range(0, 100, 5)]
        errors = {}
        for cut in cuts:
            found, wrong, false, missed, unanswered, _ = tally(truth, cut_at(scored, cut))
            errors[cut] = wrong + false + missed + unanswered
            print(f"{cut:.2f} errors={errors[cut]} wrong links={wrong + false} missed={missed}", file=sys.stderr)
        print(f"{min(cuts, key=lambda cut: (errors[cut], abs(cut - 0.5))):.2f}")
    else:
        for record, answer in cut_at(rows(sys.argv[2]), float(sys.argv[1])).items():
            print(f"{answer}\t{record}")


if __name__ == "__main__":
    main()
