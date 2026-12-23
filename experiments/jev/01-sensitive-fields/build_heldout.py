"""Held-out field names: properties of object schemas in two public API descriptions, which
nobody here wrote. Run with the two files' paths; prints records in a fixed, shuffled order.

  stripe: https://raw.githubusercontent.com/stripe/openapi/master/openapi/spec3.json
  github: https://raw.githubusercontent.com/github/rest-api-description/main/descriptions/api.github.com/api.github.com.json

The schemas were listed here before any label or any Jev answer existed. Order and the cut to
TAKE are by the SHA-256 of the record, so nothing about a record's content decides its place.
"""
import hashlib
import json
import sys

SCHEMAS = {
    "stripe": ["customer", "person", "card", "bank_account", "charge", "invoice", "product", "price",
               "subscription", "address", "issuing.cardholder", "payment_method", "account", "refund",
               "payout", "dispute", "coupon", "tax_id", "balance_transaction", "file"],
    "github": ["private-user", "repository", "organization-full", "issue", "authorization", "key",
               "deploy-key", "hook", "email", "git-user", "gpg-key", "team", "milestone", "release",
               "commit", "actions-secret", "codespace", "installation", "runner", "license"],
}
TAKE = 300


def type_of(prop):
    if "type" in prop:
        kind = prop["type"]
        return "/".join(kind) if isinstance(kind, list) else kind
    if "$ref" in prop:
        return "object"
    return "any" if not any(k in prop for k in ("anyOf", "oneOf", "allOf")) else "object"


def props(schema):
    out = dict(schema.get("properties", {}))
    for part in schema.get("allOf", []):
        out.update(part.get("properties", {}))
    return out


records = set()
for source, path in zip(("stripe", "github"), sys.argv[1:3]):
    schemas = json.load(open(path))["components"]["schemas"]
    for name in SCHEMAS[source]:
        for field, prop in props(schemas[name]).items():
            records.add(f"collection: {name} | field: {field} | type: {type_of(prop)}")
            for inner, inner_prop in props(prop).items():
                records.add(f"collection: {name} | field: {field}.{inner} | type: {type_of(inner_prop)}")
ordered = sorted(records, key=lambda r: hashlib.sha256(r.encode()).hexdigest())
print(f"{len(ordered)} fields in all; kept the first {TAKE}", file=sys.stderr)
for record in ordered[:TAKE]:
    print(record)
