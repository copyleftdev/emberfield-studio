"""Build the records and their answers from the Stripe API description. Usage:
build.py STRIPE.json OUTDIR. Writes options.txt, dev.records, dev.truth.tsv, heldout.records,
heldout.truth.tsv. A truth line is `target|target<TAB>record`."""
import hashlib
import json
import sys

schemas = json.load(open(sys.argv[1]))["components"]["schemas"]
out = sys.argv[2]


def sha(text):
    return hashlib.sha256(text.encode()).hexdigest()


def label(name):
    name = name.removeprefix("deleted_")
    return name.replace(".", "_")


marked, plain = [], []
for schema, body in sorted(schemas.items()):
    for field, prop in sorted((body.get("properties") or {}).items()):
        record = f"collection: {schema} | field: {field} | type: string"
        mark = prop.get("x-expansionResources")
        if mark:
            targets = sorted({label(ref["$ref"].rsplit("/", 1)[-1]) for ref in mark["oneOf"]})
            marked.append((schema, field, record, targets))
        elif prop.get("type") == "string" and "enum" not in prop:
            plain.append((schema, field, record, ["none"]))

marked_names = {field for _, field, _, _ in marked}
plain = [row for row in plain if row[1] not in marked_names]
options = sorted({t for _, _, _, targets in marked for t in targets})
assert "none" not in options
open(f"{out}/options.txt", "w").write("\n".join(options + ["none"]) + "\n")

for side, parity in (("dev", 0), ("heldout", 1)):
    here = lambda rows: [r for r in rows if int(sha(r[0])[:2], 16) % 2 == parity]
    positives = here(marked)
    negatives = sorted(here(plain), key=lambda r: sha(r[2]))[: len(positives)]
    rows = sorted(positives + negatives, key=lambda r: sha(r[2]))
    open(f"{out}/{side}.records", "w").write("".join(r[2] + "\n" for r in rows))
    open(f"{out}/{side}.truth.tsv", "w").write("".join("|".join(r[3]) + "\t" + r[2] + "\n" for r in rows))
    print(side, len(positives), "positives", len(negatives), "negatives", file=sys.stderr)
