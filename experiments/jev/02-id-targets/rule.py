"""The plain rule: name matching, no vocabulary of its own. Reads records on stdin and prints
`answer<TAB>record`; the answer is a collection from options.txt or `none`.

A field points at a collection when the field's words, an `id` ending dropped, end with the
collection's words (plural and singular alike). A collection that also starts with the source
collection's own leading words counts too (`treasury.x`.`transaction` is
`treasury_transaction`). The match that covers most of the field wins. Failing all that, a field
that is the tail of exactly one collection's name points there."""
import re
import sys

COLLECTIONS = [line.strip() for line in open(sys.argv[1]) if line.strip() and line.strip() != "none"]


def words(text):
    text = re.sub(r"([a-z0-9])([A-Z])", r"\1 \2", text)
    return [w for w in re.split(r"[^A-Za-z0-9]+", text.lower()) if w]


def single(word):
    return word[:-1] if word.endswith("s") and len(word) > 3 else word


def norm(parts):
    return [single(w) for w in parts]


def answer(collection, field):
    name = norm(words(field))
    while name and name[-1] == "id":
        name = name[:-1]
    home = norm(words(collection.split(".")[0])) if "." in collection else []
    best, best_score = "none", (0, 0)
    for candidate in COLLECTIONS:
        parts = norm(words(candidate))
        if name[-len(parts):] == parts:
            score = (len(parts), 0)
        elif home and parts[: len(home)] == home and name[-len(parts) + len(home):] == parts[len(home):]:
            score = (len(parts) - len(home), 1)
        else:
            continue
        if score > best_score:
            best, best_score = candidate, score
    if best == "none" and name:
        # The whole field is the tail of exactly one collection's name: `meter`, `billing_meter`.
        tails = [c for c in COLLECTIONS if norm(words(c))[-len(name):] == name]
        if len(tails) == 1:
            return tails[0]
    return best


for line in sys.stdin:
    record = line.rstrip("\n")
    match = re.fullmatch(r"collection: (.*) \| field: (.*) \| type: (.*)", record)
    print(f"{answer(match.group(1), match.group(2)) if match else 'none'}\t{record}")
