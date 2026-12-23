"""The fields of the sample database, as records: collection, field path, type.

Reads the local emulator only. Collections whose names start with `edge` are left out: they
are stress shapes (4,000 fields, odd names), not a schema anyone would label.
"""
import json
import sys
import urllib.error
import urllib.parse
import urllib.request

HOST, PROJECT = sys.argv[1], "demo-ember-supply"
ROOT = f"http://{HOST}/v1/projects/{PROJECT}/databases/(default)/documents"
DOCS, DEPTH = 40, 3


def call(url, body=None):
    request = urllib.request.Request(url, data=json.dumps(body).encode() if body is not None else None,
                                     headers={"Authorization": "Bearer owner", "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=30) as reply:
        return json.load(reply)


def kind(value):
    return next(iter(value)).removesuffix("Value")


def flatten(fields, prefix, out):
    for name, value in fields.items():
        path = f"{prefix}{name}"
        out.add((path, kind(value)))
        if "mapValue" in value:
            flatten(value["mapValue"].get("fields", {}), path + ".", out)


def walk(parent, label, depth, found):
    try:
        ids = call(f"{parent}:listCollectionIds", {}).get("collectionIds", [])
    except urllib.error.HTTPError as error:
        print(f"skipped {parent}: {error.read()[:200]!r}", file=sys.stderr)
        return
    for cid in ids:
        if cid.startswith("edge") or cid in ("phantoms", "query_lab"):
            continue
        docs = call(f"{parent}/{urllib.parse.quote(cid)}?pageSize={DOCS}").get("documents", [])
        name = f"{label}/{cid}" if label else cid
        fields = found.setdefault(name, set())
        for doc in docs:
            flatten(doc.get("fields", {}), "", fields)
        if depth < DEPTH and docs:
            below = docs[0]["name"].split("/documents/", 1)[1]
            walk(f"{ROOT}/{urllib.parse.quote(below)}", name + "/*", depth + 1, found)


found = {}
walk(ROOT, "", 1, found)
for collection in sorted(found):
    for path, type_name in sorted(found[collection]):
        print(f"collection: {collection} | field: {path} | type: {type_name}")
