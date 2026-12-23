"""Compare the BS3 realm with the declarations' live descriptors.

Run realm_guard.mts under PERRY_BS3_OWNER=1 and pass realm-v1.json
and the program's stdout. Use --node only for the full upstream addon,
which has additional methods beyond the implemented subset.
"""
import json
import sys
from collections import defaultdict
from pathlib import Path

PREFIX = "node:better-sqlite3"
entries = {e["name"]: e for e in json.loads(Path(sys.argv[1]).read_text())["declarations"]
           if e["name"] == PREFIX or e["name"].startswith(PREFIX + ".")}
node = "--node" in sys.argv
keys = defaultdict(dict)
bodies = defaultdict(dict)
functions = {}
links = {}
seen = set()
errors = []
for line in Path(sys.argv[2]).read_text().splitlines():
    tag, *args = line.split()
    if tag == "key":
        owner, key, kind, attrs = args
        keys[owner][key] = kind, int(attrs)
    elif tag == "body":
        owner, key, prop, kind, attrs = args
        bodies[owner, key][prop] = kind, int(attrs)
    elif tag == "fn":
        owner, key, length, ctor, *name = args
        functions[owner, key] = int(length), ctor == "true", json.loads(" ".join(name))
    else:
        links[tag] = args


def check(what, actual, expected):
    if actual != expected:
        errors.append(f"{what} live {actual} vs realm {expected}")


def properties(row):
    props = {p["key"]: p for p in row["properties"]}
    for key in row["own_key_order"] + row["own_symbol_order"]:
        # An ordinary constructible closure's lazy prototype is in its
        # key order even before the runtime allocates a prototype object.
        if key == "prototype" and key not in props:
            yield key, ("data", 1)
        else:
            p = props[key]
            name = "Symbol(Symbol.toStringTag)" if key == "@@toStringTag" else key
            yield name, ("get" if "get" in p else "data", p["attributes"])


def callable_member(owner, key, target):
    row = entries[target]
    seen.add(target)
    name = next(p["value"]["value"] for p in row["properties"] if p["key"] == "name")
    check(f"{owner}.{key}", functions.get((owner, key)),
          (row["length"], "prototype" in row["own_key_order"], name))
    if row["kind"] != "constructor":
        check(target, list(bodies[owner, key].items()), list(properties(row)))


for label in ("Database", "Statement", "Core", "SqliteError"):
    for path in (label, label + ".prototype"):
        target = PREFIX + "." + path
        row = entries[target]
        seen.add(target)
        want = dict(properties(row))
        actual = keys[path]
        if node and path in ("Database.prototype", "Statement.prototype", "Core.prototype"):
            actual = {k: v for k, v in actual.items() if k in want}
        check(path, list(actual.items()), list(want.items()))
        for prop in row["properties"]:
            value = prop.get("value", {})
            if value.get("kind") == "reference" and prop["key"] != "prototype":
                callable_member(path, prop["key"], value["value"])
seen.add(PREFIX)
check("namespace", list(keys["module"].items()), list(properties(entries[PREFIX])))
for prop in entries[PREFIX]["properties"]:
    if prop["value"]["kind"] == "reference":
        callable_member("module", prop["key"], prop["value"]["value"])


def result(path):
    return next(e["returns"]["fresh"] for e in entries[PREFIX + "." + path]["effects"]
                if "returns" in e)


db = result("Database")
core = next(f["value"]["fresh"] for f in db["slots"] if f["key"] == "core")
for label, obj in (("db", db), ("st", result("Core.prototype.prepare")), ("core", core)):
    want = {}
    for prop in obj["fields"]:
        name = prop["key"]
        getter = prop.get("accessor", {}).get("get")
        if getter:
            want[name] = "get", 2 * prop["enumerable"] + 4 * prop["configurable"]
            callable_member(label, name, getter)
        else:
            # RealmField carries no flags. Check these frozen fields against Node.
            want[name] = "data", 2
    if label == "db":
        want["Symbol()"] = "data", 0
    check(label, list(keys[label].items()), list(want.items()))
check("links", links.get("links"), ["true"] * 10)
check("symbol", links.get("symbol"), ["true"] * 4)
check("declarations", seen, set(entries))
if errors:
    sys.exit("\n".join(errors))
print("PASS", len(seen), "declarations,", len(keys), "holders")
