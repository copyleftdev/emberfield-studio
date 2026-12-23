"""The plain rule: name patterns over a field's path and collection. Reads records on stdin,
prints `1<TAB>record` or `0<TAB>record`.

Written from the development set and general knowledge of how such fields are named. A name is
cut into lower-case words at dots, underscores, dashes and camelCase humps, so `billing.taxId`
and `tax_id` are the same words.
"""
import re
import sys

# A word that settles it wherever it stands.
ALWAYS = {
    "email", "mail", "phone", "mobile", "fax", "telephone", "ssn", "passport", "birthday", "dob",
    "password", "passwd", "pwd", "secret", "token", "credential", "credentials", "iban", "cvc",
    "cvv", "last4", "avatar", "gravatar", "photo", "username", "login", "ip", "routing",
    "street", "postcode", "zip", "passphrase", "otp",
}
# Two words in a row that settle it.
PAIRS = {
    ("tax", "id"), ("vat", "id"), ("national", "id"), ("id", "number"), ("api", "key"),
    ("private", "key"), ("access", "key"), ("secret", "key"), ("signing", "key"),
    ("account", "number"), ("card", "number"), ("bank", "account"), ("first", "name"),
    ("last", "name"), ("full", "name"), ("display", "name"), ("user", "name"), ("legal", "name"),
    ("date", "birth"), ("postal", "code"), ("ip", "address"), ("recovery", "code"),
    ("recovery", "codes"), ("birth", "date"), ("given", "name"), ("family", "name"),
}
# Words that mean a postal address, and the parts that are sensitive only inside one.
ADDRESS = {"address", "addresses", "shipto", "shipping", "destination"}
ADDRESS_PARTS = {"city", "country", "state", "province", "region", "line1", "line2", "lines",
                 "location", "lat", "lng", "latitude", "longitude", "town"}
# Collections whose records are people: there a bare `name` is a person's.
PEOPLE = {"customer", "customers", "user", "users", "member", "members", "person", "persons",
          "people", "contact", "contacts", "employee", "employees", "manager", "author",
          "owner", "cardholder", "individual", "recipient", "committer"}


def words(text):
    text = re.sub(r"([a-z0-9])([A-Z])", r"\1 \2", text)
    return [w for w in re.split(r"[^A-Za-z0-9]+", text.lower()) if w]


def sensitive(collection, field):
    segments = field.split(".")
    last = words(segments[-1])
    # A link to an API resource is not the thing it links to, except a picture of a person.
    if last and last[-1] in ("url", "urls", "uri") and not ({"avatar", "gravatar", "photo"} & set(last)):
        return False
    if set(last) & ALWAYS:
        return True
    if any(pair in PAIRS for pair in zip(last, last[1:])):
        return True
    around = set(words(collection)) | set(words(".".join(segments[:-1])))
    # `shipTo` is two words; joined it is the one in ADDRESS.
    around |= {"".join(words(segment)) for segment in segments[:-1]}
    if set(last) & ADDRESS or "".join(last) in ADDRESS:
        return True
    if set(last) & ADDRESS_PARTS and around & ADDRESS:
        return True
    if last == ["name"] and around & PEOPLE:
        return True
    return False


for line in sys.stdin:
    record = line.rstrip("\n")
    match = re.fullmatch(r"collection: (.*) \| field: (.*) \| type: (.*)", record)
    hit = bool(match) and sensitive(match.group(1), match.group(2))
    print(f"{1 if hit else 0}\t{record}")
