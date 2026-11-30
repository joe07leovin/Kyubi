"""Rebuild the canonical seed and its runtime projection from verified public releases."""
import argparse
import ast
import hashlib
import json
import tomllib
import os
import re
import subprocess
import tempfile
import urllib.request
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CACHE = HERE / ".cache"
POLICY = json.loads((HERE / "policy.json").read_bytes())
SOURCES = json.loads((HERE / "sources.json").read_bytes())
LIMIT = POLICY["limits"]
SEED = "ontology/ont-001.json"
# The seed's groups and the field that names an entry in each. A link kind's name is the key
# the schema packs and the sealed relationship records already use.
GROUPS = {"equipment_classes": "name", "signal_properties": "name", "units": "code", "link_kinds": "name"}
PACK = "context/dictionary/ont-001.toml"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def checked(data, entry):
    require(len(data) <= LIMIT["bytes"], "source exceeds byte limit")
    require(hashlib.sha256(data).hexdigest() == entry["sha256"], "source digest mismatch")
    return data


def fetch(entry):
    CACHE.mkdir(exist_ok=True)
    path = CACHE / entry["sha256"]
    if path.exists():
        with path.open("rb") as stream:
            return checked(stream.read(LIMIT["bytes"] + 1), entry)
    request = urllib.request.Request(entry["url"], headers={"User-Agent": "Kyubi-ontology/0.2"})
    with urllib.request.urlopen(request, timeout=45) as response:
        data = checked(response.read(LIMIT["bytes"] + 1), entry)
    atomic(path, data)
    return data


def atomic(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as stream:
        tmp = Path(stream.name)
        try:
            stream.write(data)
            stream.close()
            os.replace(tmp, path)
        finally:
            tmp.unlink(missing_ok=True)


def baseline(path):
    return subprocess.check_output(["git", "show", POLICY["base"] + ":" + path], cwd=ROOT)


def identity(key, identifier):
    return {**{k: SOURCES[key][k] for k in ("source", "version", "licence")}, "source_id": identifier}


def add_origin(row, origin):
    origins = row.setdefault("provenance", [])
    if origin not in origins:
        origins.append(origin)


def word(value):
    require(isinstance(value, str) and 0 < len(value) <= LIMIT["word"]
            and value == value.strip() and value.isprintable(), "invalid word or unit")
    return value


def slug(value):
    name = re.sub(r"(?<=[a-z0-9])(?=[A-Z])", "-", word(value)).lower()
    require(re.fullmatch("[a-z0-9-]+", name), "invalid identifier " + value)
    return name


def hierarchy(rows):
    require(len(rows) <= LIMIT["entries"], "hierarchy exceeds entry limit")
    for name in rows:
        seen = set()
        while name:
            require(name in rows, "unknown parent " + name)
            require(name not in seen, "cyclic hierarchy at " + name)
            require(len(seen) < LIMIT["depth"], "hierarchy exceeds depth limit")
            seen.add(name)
            name = rows[name].get("parent")


def english_label(name):
    """Turn a publication's class or measurement name into sentence-case words."""
    text = re.sub(r"([A-Z])([A-Z][a-z])", r"\1 \2", word(name))
    text = re.sub(r"([a-z0-9])([A-Z])", r"\1 \2", text)
    words = re.split(r"[-_\s]+", text)
    label = " ".join(w if w.isupper() else w.lower() for w in words)
    return label[:1].upper() + label[1:]


class Seed:
    def __init__(self):
        self.doc = json.loads(baseline(SEED))
        self.doc.update(version=POLICY["version"], comment="Imported relationships are draft hints. See ontology/NOTICE and draft_rules on each class.")
        self.groups = {}
        self.publication_names = {}
        self.conflicts = []
        self.languages = json.loads((ROOT / "ontology/sources.json").read_bytes())["languages"]
        self.localized = {tag: {} for tag in self.languages}
        for group, key in GROUPS.items():
            self.groups[group] = {r[key]: r for r in self.doc.setdefault(group, [])}
            for row in self.doc[group]:
                add_origin(row, dict(source="Kyubi", source_id=group + "/" + row[key], version="0.1", licence="project-owned"))

    def localize(self, tag, group, key, label, synonyms, origin):
        forms = list(dict.fromkeys(word(value) for value in synonyms if value != label))
        if label:
            self.localized[tag][group, key] = (word(label), forms, [origin])

    def term(self, group, name, label, origin, *, published=True):
        terms = self.groups[group]
        if published:
            self.publication_names.setdefault((group, name), label)
        if name not in terms:
            require(len(terms) < LIMIT["entries"], "term budget exceeded")
            terms[name] = dict(name=name, description=word(label))
        add_origin(terms[name], origin)
        return terms[name]

    def rule(self, owner, field, target, origin):
        row = self.groups["equipment_classes"][owner]
        if field == "parent":
            if row.get(field) == target:
                return
            if field in row:
                self.conflicts.append(f"{owner}: retained {row[field]}, omitted parent {target}")
                return
            row[field] = target
        else:
            targets = row.setdefault(field, [])
            if target not in targets:
                targets.append(target)
        row.setdefault("draft_rules", []).append(dict(field=field, target=target, status="draft", provenance=origin))

    def finish(self):
        for group, rows in self.groups.items():
            if group in ("equipment_classes", "signal_properties"):
                hierarchy(rows)
            self.doc[group] = list(rows.values())
        return self.doc


def dotted(node):
    """`Plant.Piping` as written in the model, or None for anything else."""
    parts = []
    while isinstance(node, ast.Attribute):
        parts.append(node.attr)
        node = node.value
    if not isinstance(node, ast.Name):
        return None
    return ".".join(reversed([*parts, node.id]))


def syntax_model(key, config):
    """One module of a standard published as declarations in program syntax. It is read as
    syntax only: no upstream statement is executed. Which names are packages, classes and
    part properties is the policy's data; the dotted path of every class is the standard's
    own, taken from the aliases the module itself declares (`PIPING = Plant.Piping`)."""
    model = ast.parse(fetch(SOURCES[key]).decode("utf-8-sig"))
    require(len(model.body) <= LIMIT["entries"], "model exceeds declaration limit")
    aliases = {}
    classes = {}
    parts = []

    def path(node):
        if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and node.value.id in aliases:
            return aliases[node.value.id] + "." + node.attr
        return None

    for stmt in model.body:
        if not isinstance(stmt, ast.Assign):
            continue
        call = stmt.value if isinstance(stmt.value, ast.Call) else None
        kind = getattr(call.func, "id", None) if call else None
        names = [t.id for t in stmt.targets if isinstance(t, ast.Name)]
        if names and (kind in config["packages"] or isinstance(stmt.value, ast.Attribute)):
            # `ALIAS = Root.Package`, `ALIAS = Root.Package = PACKAGE()` or `Root = MODEL(...)`.
            written = [dotted(t) for t in stmt.targets if isinstance(t, ast.Attribute)]
            if isinstance(stmt.value, ast.Attribute):
                written.append(dotted(stmt.value))
            # A path starts at a root the module named earlier (`R = MODEL(name='Plant')`).
            written = [".".join([aliases.get(w.split(".")[0], w.split(".")[0]), *w.split(".")[1:]]) for w in written if w]
            given = next((k.value.value for k in call.keywords if k.arg == config["package_name"]
                          and isinstance(k.value, ast.Constant) and isinstance(k.value.value, str)), None) if call else None
            for name in names:
                aliases[name] = next((w for w in written if w), given or name)
            continue
        target = stmt.targets[0]
        args = {k.arg: k.value for k in call.keywords} if call else {}
        if kind in config["classes"] and path(target):
            supers = [path(p) for p in getattr(args.get(config["parents"]), "elts", [])]
            classes[path(target)] = [p for p in supers if p]
        elif kind in config["parts"] and isinstance(target, ast.Attribute):
            owner, part = path(target.value), path(args.get(config["part_type"]))
            if owner and part:
                parts.append((owner, part, owner + "." + target.attr))
    return classes, parts


def syntax_models(seed):
    """Every standard the policy lists as a syntax model, each from as many pinned modules as
    its publisher split it into. A class's parent is its one parent inside its own module, or,
    when it has none there, its one parent in the standard's other modules; more than one is
    left for a person and listed."""
    for config in POLICY["syntax_models"]:
        classes, parts, source = {}, [], {}
        for key in config["sources"]:
            found, links = syntax_model(key, config)
            for name in found:
                require(name not in classes, "class declared twice: " + name)
                source[name] = key
            classes.update(found)
            parts.extend((key, *link) for link in links)
        local = lambda name: name.rsplit(".", 1)[-1]
        package = lambda name: name.rsplit(".", 1)[0]
        slugs = {}
        for name in classes:
            require(slugs.setdefault(slug(local(name)), name) == name, "two classes share a name: " + local(name))
            seed.term(config["group"], slug(local(name)), local(name), identity(source[name], name))
        for name, supers in classes.items():
            known = [p for p in supers if p in classes]
            near = [p for p in known if package(p) == package(name)]
            chosen = near if near else known
            if len(chosen) == 1:
                seed.rule(slug(local(name)), "parent", slug(local(chosen[0])), identity(source[name], name))
            elif len(chosen) > 1:
                seed.conflicts.append(f"{local(name)}: omitted multiple local parents {', '.join(local(p) for p in chosen)}")
        for key, owner, part, where in parts:
            if owner in classes and part in classes:
                seed.rule(slug(local(owner)), "parts", slug(local(part)), identity(key, where))


def nodeset(seed, key):
    raw = fetch(SOURCES[key])
    require(b"<!DOCTYPE" not in raw and b"<!ENTITY" not in raw, "XML declarations refused")
    root = ET.fromstring(raw)
    require(len(root) <= LIMIT["entries"], "too many nodes")
    model = root.find("{*}Models/{*}Model")
    require(model.get("Version") == SOURCES[key]["version"], "unexpected NodeSet version")
    uri = model.attrib["ModelUri"]
    config = POLICY["models"][key]
    nodes = {n.attrib["NodeId"]: n for n in root if "NodeId" in n.attrib}
    def origin(n):
        return identity(key, uri + "#" + n.attrib["NodeId"])
    cls = nodes[config["class_id"]]
    seed.term("equipment_classes", config["term"], cls.attrib["BrowseName"].split(":")[-1], origin(cls))
    node = nodes[config["group"]]
    for label in reversed(config["group_path"]):
        require(node.attrib["BrowseName"] == label, "unexpected measurement path")
        if "ParentNodeId" in node.attrib:
            node = nodes[node.attrib["ParentNodeId"]]
    require(node is cls, "measurement group belongs to another class")
    for n in nodes.values():
        if n.tag.endswith("}UAVariable") and n.get("ParentNodeId") == config["group"]:
            label = n.attrib["BrowseName"].split(":")[-1]
            if label in config["exclude"]:
                continue
            name = config["names"].get(label, slug(label))
            seed.term("signal_properties", name, label, origin(n))
            seed.rule(config["term"], "can_have", name, origin(n))


def qudt(seed):
    from rdflib import Graph, Namespace, RDF, RDFS
    q = Namespace("http://qudt.org/schema/qudt/")
    kinds = Namespace("http://qudt.org/vocab/quantitykind/")
    units = Namespace("http://qudt.org/vocab/unit/")
    graphs = {k: Graph().parse(data=fetch(SOURCES[k]), format="turtle") for k in ("kinds", "units")}
    def localized(graph, uri, group, key, source):
        for tag in seed.languages:
            labels = sorted({str(v) for v in graph.objects(uri, RDFS.label) if v.language == tag})
            if labels:
                from rdflib.namespace import SKOS
                aliases = sorted({str(v) for v in graph.objects(uri, SKOS.altLabel) if v.language == tag})
                seed.localize(tag, group, key, labels[0], labels[1:] + aliases, identity(source, str(uri)))

    names = {}
    for key in POLICY["quantity_kinds"]:
        uri = kinds[key]
        require((uri, RDF.type, q.QuantityKind) in graphs["kinds"], "unknown quantity kind " + key)
        label = sorted(str(v) for v in graphs["kinds"].objects(uri, RDFS.label) if v.language == "en")
        name = POLICY["quantity_names"].get(key, slug(key))
        seed.term("signal_properties", name, label[0] if label else key, identity("kinds", str(uri)))
        localized(graphs["kinds"], uri, "signal_properties", name, "kinds")
        names[uri] = name
    rows = seed.groups["units"]
    forms = {v.casefold(): r["code"] for r in rows.values() for v in (r["code"], r["display"])}
    for key in POLICY["units"]:
        uri = units[key]
        g = graphs["units"]
        require((uri, RDF.type, q.Unit) in g, "unknown unit " + key)
        symbols = sorted({word(str(v)) for v in g.objects(uri, q.symbol)})
        require(len(symbols) == 1, "missing or ambiguous unit symbol " + key)
        display = symbols[0]
        code = POLICY["legacy_units"].get(key, display)
        if code in rows and key not in POLICY["legacy_units"]:
            seed.conflicts.append(f"{key}: omitted unreviewed overlap with unit {code}")
            continue
        targets = {names[v] for v in g.objects(uri, q.unitForQuantityKind) if v in names}
        if code not in rows:
            if any(v.casefold() in forms for v in (code, display)):
                seed.conflicts.append(f"{key}: omitted colliding unit spelling {display}")
                continue
            rows[code] = dict(code=code, display=display)
            forms.update({v.casefold(): code for v in (code, display)})
            if len(targets) == 1:
                rows[code]["measures"] = targets.pop()
            elif targets:
                seed.conflicts.append(f"{key}: left measure open among {', '.join(sorted(targets))}")
        elif targets and rows[code].get("measures") not in targets:
            seed.conflicts.append(f"{key}: retained original measure for {code} over {', '.join(sorted(targets))}")
        add_origin(rows[code], identity("units", str(uri)))
        localized(g, uri, "units", code, "units")


def wikidata(seed):
    classes = seed.groups["equipment_classes"]
    owners = {v.casefold(): r["name"] for r in classes.values() for v in [r["name"], *r.get("synonyms", [])]}
    for key, src in SOURCES.items():
        if src["source"] != "Wikidata":
            continue
        rev = json.loads(fetch(src))["query"]["pages"][0]["revisions"][0]
        item = json.loads(rev["slots"]["main"]["content"])
        require(item["id"] == key and str(rev["revid"]) == src["version"], "wrong Wikidata item or revision")
        row = classes[src["term"]]
        add_origin(row, identity(key, key))
        for tag in seed.languages:
            label = item["labels"].get(tag)
            if label:
                seed.localize(tag, "equipment_classes", row["name"], label["value"],
                              [a["value"] for a in item["aliases"].get(tag, [])], identity(key, key))
        for term in [item["labels"]["en"], *item["aliases"].get("en", [])]:
            label = word(term["value"])
            owner = owners.get(label.casefold())
            if owner is None:
                row.setdefault("synonyms", []).append(label)
                owners[label.casefold()] = row["name"]
            elif owner != row["name"]:
                seed.conflicts.append(f"{key}: {label} already belongs to {owner}")


def additions(seed):
    """Kyubi's own words no imported source has (tools/seed_ontology/additions.json): kept by
    every regeneration, each with its own provenance; vocabulary only, never a rule."""
    hand = json.loads((HERE / "additions.json").read_bytes())
    for group in ("equipment_classes", "signal_properties"):
        for row in hand[group]:
            name = slug(row["name"])
            origin = dict(source=word(hand["source"]), source_id=group + "/" + name,
                          version=word(hand["version"]), licence=word(hand["licence"]))
            term = seed.term(group, name, row["description"], origin, published=False)
            # Kyubi's own sentence describes its word, also where a standard has the same word.
            term["description"] = word(row["description"])
            if row.get("generic"):
                require(group == "signal_properties", "only a measure can be generic")
                term["generic"] = True
    for row in hand.get("link_kinds", []):
        name = word(row["name"])
        require(re.fullmatch("[a-z0-9_]+", name), "invalid link kind " + name)
        origin = dict(source=word(hand["source"]), source_id="link_kinds/" + name,
                      version=word(hand["version"]), licence=word(hand["licence"]))
        links = seed.groups["link_kinds"]
        links.setdefault(name, dict(name=name))
        links[name].update(description=word(row["description"]), label=word(row["label"]), back=word(row["back"]))
        add_origin(links[name], origin)
        # The declarations of a published standard that say the same thing: a file of that
        # standard is understood through these, never through the English label.
        for said in row.get("named_by", []):
            add_origin(links[name], identity(said["source"], word(said["id"])))
    for row in hand.get("synonyms", []):
        group = row["group"]
        require(group in ("equipment_classes", "signal_properties"), "unknown group " + group)
        target = seed.groups[group].get(slug(row["of"]))
        require(target is not None, "synonym of an unknown word " + row["of"])
        alias = word(row["word"])
        if alias not in target.setdefault("synonyms", []):
            target["synonyms"].append(alias)
        add_origin(target, dict(source=word(hand["source"]), source_id=group + "/" + target["name"] + "#" + alias,
                                version=word(hand["version"]), licence=word(hand["licence"])))


def collect():
    seed = Seed()
    syntax_models(seed)
    for key in POLICY["models"]:
        nodeset(seed, key)
    qudt(seed)
    wikidata(seed)
    additions(seed)
    return seed


def assemble():
    seed = collect()
    return seed.finish(), seed.conflicts


def project(doc):
    # Reuse the existing pack grammar and bindings at the same baseline as the home-grown data.
    old = baseline(PACK).decode()
    grammar = old[old.index("[bindings]"):old.index("[[equipment_classes]]")].rstrip()
    dump = lambda x: json.dumps(x, ensure_ascii=False)
    out = ["# Generated from ontology/ont-001.json. Attribution travels with this pack.",
           *[("# " + line).rstrip() for line in (ROOT / "ontology/NOTICE").read_text(encoding="utf-8").splitlines()],
           'id = ' + dump(doc["id"]), 'representation_folder = "representations/ont-001"', 'language_folder = "languages"',
           'base_language = ' + dump(POLICY["base_language"]), 'version = ' + dump(doc["version"]),
           next(line for line in old.splitlines() if line.startswith("sorts =")), "", grammar]
    # Links and rules by number (docs/designs/thesaurus.md): the loader reads them through the
    # pack's own grammar; nothing is keyed by an English word.
    ids = {row["name"]: row["id"] for group in ("equipment_classes", "signal_properties") for row in doc[group]}
    numbered = {"parent": "broader", "must_have": "must_have", "can_have": "can_have",
                "cannot_have": "cannot_have", "parts": "parts"}
    roles = json.loads((ROOT / "context/dictionary/representations/ont-001/pack.json").read_bytes())["meanings"]
    for group in GROUPS:
        for row in doc[group]:
            out.extend(["", "[[" + group + "]]"])
            for field in ("name", "description", "isa_letter", "generic", "code", "display", "measures", "id"):
                if field in row:
                    out.append(field + " = " + dump(row[field]))
                    if group == "signal_properties" and field == "name" and row[field] in roles:
                        out.append("semantic_role = " + dump(roles[row[field]]))
            if group in ("equipment_classes", "signal_properties"):
                draft = {(r["field"], r["target"]) for r in row.get("draft_rules", [])}
                for field, key in numbered.items():
                    targets = [t for t in ([row[field]] if field == "parent" and field in row else row.get(field, []))
                               if (field, t) not in draft]
                    if targets:
                        out.append(key + " = " + (str(ids[targets[0]]) if field == "parent"
                                                  else "[" + ", ".join(str(ids[t]) for t in targets) + "]"))
            rules = row.get("draft_rules", [])
            for field, key in (("parent", "broader"), ("parts", "parts"), ("can_have", "can_have")):
                targets = list(dict.fromkeys(r["target"] for r in rules if r["field"] == field))
                if targets:
                    out.append("advisory." + key + " = " + (str(ids[targets[0]]) if field == "parent"
                                                            else "[" + ", ".join(str(ids[t]) for t in targets) + "]"))
    return "\n".join(out) + "\n"


def check_registry_history(previous, current):
    """A sealed number keeps its meaning even after its alias leaves the live dictionary."""
    owners = {pack["dictionary"]: pack for pack in current}
    for old in previous:
        owner = old["dictionary"]
        require(owner in owners, f"lost published dictionary: {owner}")
        pack = owners[owner]
        retired = {record["id"]: record["replaced_by"] for record in pack.get("retired", [])}
        for record in old.get("retired", []):
            require(retired.get(record["id"]) == record["replaced_by"],
                    f"changed retirement: {owner} {record['id']}")
        for group, aliases in old["entries"].items():
            for alias, number in aliases.items():
                require(number in retired or pack["entries"].get(group, {}).get(alias) == number,
                        f"lost or reassigned ID: {owner} {number} ({alias})")


def dictionary_allocations(packs, dictionary, vocabulary):
    """Check global ownership before resolving this dictionary's legacy names."""
    blocks = []
    owners = set()
    live = {}
    retired = {}
    promotions = {}
    selected = None
    for pack in packs:
        owner = pack["dictionary"]
        first, last = pack["first"], pack["last"]
        require(owner not in owners, f"duplicate dictionary block: {owner}")
        owners.add(owner)
        require(type(first) is int and type(last) is int and 0 < first <= last < 2**32,
                f"invalid ID range: {owner}")
        require(all(last < low or first > high for low, high in blocks),
                f"overlapping ID range: {owner}")
        blocks.append((first, last))
        for names in pack["entries"].values():
            for alias, number in names.items():
                require(type(number) is int and first <= number <= last,
                        f"ID outside {owner}: {alias}")
                require(number not in live, f"duplicate concept ID: {number}")
                live[number] = owner
        for record in pack.get("retired", []):
            number, target = record["id"], record["replaced_by"]
            require(type(number) is int and first <= number <= last, f"retired ID outside {owner}")
            require(type(target) is int and target > 0, f"invalid replacement for {number}")
            require(number not in retired, f"duplicate retired ID: {number}")
            retired[number] = (owner, target)
        for record in pack.get("promotions", []):
            number, source = record["id"], record["promoted_from"]
            require(type(number) is int and first <= number <= last, f"promoted ID outside {owner}")
            require(type(source) is int and source > 0, f"invalid promotion source for {number}")
            require(source not in promotions, f"duplicate promotion source: {source}")
            promotions[source] = number
        if owner == dictionary:
            selected = pack["entries"]
    for number, (owner, target) in retired.items():
        require(number not in live, f"retired ID still live: {number}")
        require(target in live, f"replacement must be live: {target}")
        if live[target] != owner:
            require(promotions.get(number) == target, f"missing promotion from {number} to {target}")
    for source, target in promotions.items():
        require(source in retired and target in live and retired[source][1] == target
                and retired[source][0] != live[target], f"invalid promotion from {source} to {target}")
    require(selected is not None, f"missing ID block: {dictionary}")
    for axis, names in vocabulary.items():
        require(set(selected.get(axis, {})) == set(names),
                f"ID registry disagrees with {dictionary} {axis}")
    return selected


def language_pack(tag, rows, settings, dictionary, entries):
    dump = lambda x: json.dumps(x, ensure_ascii=False)
    lines = ["# Generated from pinned ontology sources.", "language = " + dump(tag),
             "name = " + dump(settings["name"]), "dictionary = " + dump(dictionary), "", "[fold]"]
    lines.extend(f"{key} = {dump(value)}" for key, value in settings["fold"].items())
    for (group, key), (label, synonyms, origins, *more) in sorted(rows.items()):
        lines.extend(["", "[[" + group + "]]",
                      "id = " + str(entries[group][key]),
                      ("display" if group == "units" else "label") + " = " + dump(label)])
        if more:
            lines.append("back = " + dump(more[0]))
        if synonyms:
            lines.append("synonyms = " + dump(synonyms))
        sources = ["{ " + ", ".join(f"{k} = {dump(v)}" for k, v in origin.items()) + " }"
                   for origin in origins]
        lines.append("provenance = [" + ", ".join(sources) + "]")
    return "\n".join(lines) + "\n"


def outputs():
    seed = collect()
    doc, conflicts = seed.finish(), seed.conflicts
    counts = {}
    for group in GROUPS:
        for row in doc[group]:
            for src in {p["source"] for p in row["provenance"]}:
                counts.setdefault(src, Counter())[group] += 1
            for rule in row.get("draft_rules", []):
                counts[rule["provenance"]["source"]][rule["field"]] += 1
    for src, totals in counts.items():
        print(src, dict(totals))
    print("Final:", {g: len(doc[g]) for g in GROUPS})
    for c in conflicts:
        print(c)
    registry = tomllib.loads((ROOT / "ontology/id-ranges.toml").read_text(encoding="utf8"))
    allocations = dictionary_allocations(registry["packs"], doc["id"], seed.groups)
    for group, aliases in allocations.items():
        for row in doc[group]:
            row["id"] = aliases[row[GROUPS[group]]]
    files = {SEED: json.dumps(doc, ensure_ascii=False, indent=2) + "\n", PACK: project(doc)}
    base_language = POLICY["base_language"]
    require(base_language not in seed.localized, "base language also listed as a translation")
    base_rows = {}
    for group, terms in seed.groups.items():
        for key, row in terms.items():
            if group == "link_kinds":
                base_rows[group, key] = (row["label"], [], row["provenance"], row["back"])
                continue
            if group == "units":
                label = row["display"]
            else:
                name = seed.publication_names.get((group, key), row["name"])
                label = POLICY["english_labels"].get(group, {}).get(key, english_label(name))
            base_rows[group, key] = (label, row.get("synonyms", []), row["provenance"])
    for tag, rows in {base_language: base_rows, **seed.localized}.items():
        require(re.fullmatch(r"[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*", tag), "unsafe language filename")
        settings = POLICY["language_profiles"][tag]
        files[f"context/dictionary/languages/{tag}.toml"] = language_pack(tag, rows, settings, doc["id"], allocations)
        print(tag, {g: (sum(group == g for group, _ in rows), len(doc[g])) for g in seed.groups})
    return files


def allocate():
    """Give every new entry the next free permanent number of its dictionary's block and write
    it into the registry beside the others. A number already given is never touched."""
    seed = collect()
    seed.finish()
    path = ROOT / "ontology/id-ranges.toml"
    text = path.read_text(encoding="utf8")
    registry = tomllib.loads(text)
    pack = next(p for p in registry["packs"] if p["dictionary"] == seed.doc["id"])
    taken = {n for names in pack["entries"].values() for n in names.values()}
    taken |= {r["id"] for r in pack.get("retired", [])}
    lines = text.split("\n")
    start = next(i for i, line in enumerate(lines) if line.strip() == "dictionary = " + json.dumps(pack["dictionary"]))
    added = 0
    for group, rows in seed.groups.items():
        missing = sorted(set(rows) - set(pack["entries"].get(group, {})))
        if not missing:
            continue
        title = f"[packs.entries.{group}]"
        if not any(lines[i].strip() == title for i in range(start, len(lines))):
            last = next((i for i in range(start + 1, len(lines)) if lines[i].startswith("[[")), len(lines))
            while last > start and not lines[last - 1].strip():
                last -= 1
            lines[last:last] = ["", title]
        head = next(i for i in range(start, len(lines)) if lines[i].strip() == title)
        end = next((i for i in range(head + 1, len(lines)) if lines[i].startswith("[")), len(lines))
        while end > head + 1 and not lines[end - 1].strip():
            end -= 1
        fresh = []
        number = pack["first"]
        for name in missing:
            while number in taken:
                number += 1
            require(number <= pack["last"], "the dictionary's ID block is full")
            taken.add(number)
            fresh.append(f"{json.dumps(name)} = {number}")
        lines[end:end] = fresh
        added += len(fresh)
    atomic(path, "\n".join(lines).encode("utf8"))
    print("allocated", added)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare both generated files without writing")
    parser.add_argument("--allocate", action="store_true", help="give new entries their permanent numbers in ontology/id-ranges.toml, then stop")
    args = parser.parse_args()
    if args.allocate:
        allocate()
        raise SystemExit(0)
    for filename, content in outputs().items():
        path = ROOT / filename
        data = content.encode()
        if args.check:
            require(data == path.read_bytes(), "regenerate " + filename)
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            atomic(path, data)
