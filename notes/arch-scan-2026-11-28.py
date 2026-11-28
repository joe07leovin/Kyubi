"""Small architecture scan of main: which non-adapter crates name a vendor, standard or file
format in their own source (tests and comments left out), and a few other coupling signs."""
import os, re, collections, sys

ROOT = sys.argv[1]
NAMES = ["dexpi", "ignition", "perspective", "fuxa", "eplan", "siemens", "rockwell", "mitsubishi",
         "sparkplug", "influx", "postgres", "mysql", "sqlserver", "grafana", "tulip", "openmaint",
         "wikidata", "automationml", "aveva", "kepware", "mqtt", "opcua", "opc_ua", "modbus"]
word = re.compile(r"\b(" + "|".join(NAMES) + r")", re.I)
crates = os.path.join(ROOT, "crates")
hits = collections.defaultdict(collections.Counter)
manifest_dir = collections.Counter()
str_kind = collections.Counter()
sizes = collections.Counter()
big = []
for crate in sorted(os.listdir(crates)):
    src = os.path.join(crates, crate, "src")
    if not os.path.isdir(src):
        continue
    for base, _, files in os.walk(src):
        for f in files:
            if not f.endswith(".rs") or "test" in f:
                continue
            path = os.path.join(base, f)
            text = open(path, encoding="utf-8", errors="replace").read()
            # drop test modules at the end of a file and comment lines
            cut = text.find("#[cfg(test)]")
            if cut >= 0:
                text = text[:cut]
            lines = [l for l in text.split("\n") if not l.lstrip().startswith("//")]
            sizes[crate] += len(lines)
            if len(lines) > 1500:
                big.append((len(lines), os.path.relpath(path, ROOT).replace("\\", "/")))
            body = "\n".join(lines)
            for m in word.finditer(body):
                hits[crate][m.group(1).lower()] += 1
            manifest_dir[crate] += body.count("CARGO_MANIFEST_DIR")
            str_kind[crate] += len(re.findall(r'(?:kind|how|sure)(?:\.as_str\(\))?\s*(?:==|!=)\s*"[a-z_]+"|matches!\([^)]*kind[^)]*"[a-z_]+"', body))

def adapter(c):
    return c.startswith("native-") or c.startswith("adapter-") or c in ("kyubi-connectors",)

print("crates with source:", len(sizes), " lines (no tests, no comments):", sum(sizes.values()))
core = {c: h for c, h in hits.items() if not adapter(c)}
print("\nNON-ADAPTER crates naming a vendor/standard/format in code:", len(core), "of", len([c for c in sizes if not adapter(c)]))
for c, h in sorted(core.items(), key=lambda x: -sum(x[1].values()))[:22]:
    print(f"  {c:32} {sum(h.values()):5}  " + ", ".join(f"{k} {v}" for k, v in h.most_common(5)))
print("\nreads the source tree at run time (CARGO_MANIFEST_DIR outside tests):")
for c, n in manifest_dir.most_common(8):
    if n: print(f"  {c:32} {n}")
print("\ncompares a kind/how/sure to an English word in code:")
for c, n in str_kind.most_common(10):
    if n: print(f"  {c:32} {n}")
print("\nfiles over 1500 lines:")
for n, p in sorted(big, reverse=True)[:12]:
    print(f"  {n:6} {p}")
