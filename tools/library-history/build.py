"""Second half of dump.sh: shipped.txt and the old-document fixtures."""
import hashlib, json, os, subprocess, sys

work, out, tags = sys.argv[1], sys.argv[2], sys.argv[3:]
libraries = {t: {e["key"]: e["prototype"] for e in json.load(open(f"{work}/{t}.json"))} for t in tags}

# scripts of the releases first; keep what was recorded since the last release
table = os.path.join(out, "shipped.txt")
lines, seen = [], set()
for tag in tags:
    for key, p in libraries[tag].items():
        digest = hashlib.sha256(p["source"].encode()).hexdigest()
        if (key, digest) not in seen:
            seen.add((key, digest))
            lines.append(f"{key} {digest} {tag}")
if os.path.exists(table):
    for line in open(table).read().splitlines():
        words = line.split()
        if words and not line.startswith("#") and (words[0], words[1]) not in seen:
            lines.append(line)
with open(table, "w") as f:
    f.write("# Every script the library shipped: key, SHA-256 of the script, first release.\n")
    f.write("# See upgrade.rs (D-064).\n")
    f.write("\n".join(lines) + "\n")


def mark(value):
    """The scripts' FNV-1a mark of a JSON value (ASCII only here)."""
    text = value if isinstance(value, str) else json.dumps(value, separators=(",", ":"))
    h = 0x811C9DC5
    for c in text:
        h = ((h ^ ord(c)) * 0x01000193) & 0xFFFFFFFF
    return f"{h:x}:{len(text)}"


def fixture(tag, name, objects, links=(), edit=None):
    """A document of `tag` with one instance per (id, library key, fields)."""
    prototypes, ids, instances = [], {}, []
    for id, key, fields in objects:
        if key not in ids:
            ids[key] = len(ids) + 1
            p = dict(libraries[tag][key], id=ids[key])
            prototypes.append(p)
        instances.append(dict({"id": id, "prototype": ids[key], "origin": [id * 400.0, 40.0]}, **fields))
    if edit:
        edit(prototypes, ids)
    doc = {
        "version": 3, "next_id": 1, "entities": [], "camera": {"pan_x": 0.0, "pan_y": 0.0, "zoom": 1.0},
        "prototypes": prototypes, "next_prototype_id": len(prototypes) + 1,
        "instances": instances, "nextInstanceId": max(i for i, _, _ in objects) + 1,
        "links": [{"id": n + 1, "from": {"instance": a, "slot": b}, "to": {"instance": c, "slot": d}}
                  for n, (a, b, c, d) in enumerate(links)],
        "nextLinkId": len(links),
    }
    source = f"{work}/{name}.json.in"
    json.dump(doc, open(source, "w"))
    subprocess.run([f"{work}/{tag}.bin", source, os.path.join(out, "fixtures", f"{name}.fcx")], check=True)


# a table that never had its size set (the library's default has grown since)
fixture("v0.7.0", "v0.7.0-table", [
    (1, "table", {}),
    (2, "map", {"propertyValues": {"expression": "value * 2"}}),
])

AT = 1790000000000
sent = {"content": mark(["ana@example.com", "Menu", "hello", []]), "run": 5000, "at": AT, "to": ["ana@example.com"]}
mail = {"propertyValues": {"to": "ana@example.com", "subject": "Menu", "auto": True, "run": 5000},
        "slotValues": {"text": "hello"}, "memory": sent}
# v0.15 left attached files out of its mark of what was sent
fixture("v0.15.0", "v0.15.0-send", [
    (1, "send-email", mail),
    (2, "table-file", {"propertyValues": {"file": "@CSV@", "width": 300}}),
])


def edited_copy(prototypes, ids):
    mine = dict(libraries["v0.22.0"]["table-file"], id=len(prototypes) + 1, name="Table file 2")
    mine["source"] += "// my change\n"
    prototypes.append(mine)


report = {"title": "Report", "format": "pdf", "upstream": True}
fixture("v0.22.0", "v0.22.0-effects", [
    (1, "send-email", dict(mail, memory=dict(sent, content=mark(["ana@example.com", "Menu", "hello", [], []])))),
    (2, "ai-agent", {"propertyValues": {"run": 700, "task": "Summarize."}, "slotValues": {"in": "x"},
                     "memory": {"key": mark(["Summarize.", "", False, "x"]), "answer": "saved words", "at": AT, "run": 700},
                     "cache": {"out": "saved words"}}),
    (3, "report", {"propertyValues": {"run": 800}, "slotValues": {"a": "part"},
                   "memory": {"key": mark(["Report", "pdf", True, ["part"]]), "run": 800, "at": AT, "name": "kept.pdf", "size": 1}}),
    (4, "table-file", {"propertyValues": {"file": "@CSV@", "width": 300, "title": "Stock"},
                       "cache": {"rows": [{"item": "desk", "qty": "2"}]}}),
    (5, "table-select", {"propertyValues": {"columns": "item"}}),
], links=[(4, "rows", 5, "rows")], edit=edited_copy)

# the boxes that got controls on them after v0.28 (D-065)
effects = [
    (1, "send-email", dict(mail, memory=dict(sent, content=mark(["ana@example.com", "Menu", "hello", [], []])))),
    (2, "ai-agent", {"propertyValues": {"run": 700, "task": "Summarize."}, "slotValues": {"in": "x"},
                     "memory": {"key": mark(["Summarize.", "", False, "x"]), "answer": "saved words", "at": AT, "run": 700},
                     "cache": {"out": "saved words"}}),
    (3, "report", {"propertyValues": {"run": 800}, "slotValues": {"a": "part"},
                   "memory": {"key": mark(["Report", "pdf", True, ["part"]]), "run": 800, "at": AT, "name": "kept.pdf", "size": 1}}),
    (4, "table-file", {"propertyValues": {"file": "@CSV@", "width": 300}}),
    (5, "push-button", {"propertyValues": {"press": 900, "label": "Go"}}),
    # c is beyond the count, but linked
    (6, "switch", {"propertyValues": {"a": True, "count": 2}}),
    (7, "log", {}),
    (8, "interval", {"propertyValues": {"running": False}}),
]
fixture("v0.28.0", "v0.28.0-controls", effects, links=[
    (5, "pulse", 1, "run"), (5, "down", 7, "in"), (6, "a", 3, "run"), (6, "c", 2, "run"),
])
