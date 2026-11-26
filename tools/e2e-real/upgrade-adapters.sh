#!/bin/bash
# The upgrade case on a signed site: the walk's site (postgres-1 pinned to the installed
# native-postgres), then a new program whose native-postgres has other bytes, same version.
set -u
OLD=/home/user/tmp-kyubi/walk-program
NEW=/home/user/tmp-kyubi/new-program
SITE=/home/user/tmp-kyubi/upgrade-site
T=/home/user/kyubi-target-merge/release
CONF=$SITE/settings/kyubi.toml
export KYUBI_DATABASE_USER=example_writer KYUBI_DATABASE_PASSWORD=example-writer-1 PGPASSWORD=example-writer-1
P="psql -h 127.0.0.1 -p 55432 -U example_writer -d example_plant -At"
pins() { python3 -c "
import json,pathlib
b=pathlib.Path('$SITE/data/mapping.csv.bundles'); c=json.loads((b/(b/'current').read_text().strip()/'collection.json').read_text())
print(' '.join(x['version']+' '+x['digest'][:12] for x in c['installed']['source'] if x['id']=='postgres-1'))"; }
registry() { python3 -c "
import tomllib
r=tomllib.loads(open('$SITE/data/adapter-packages/installed.toml').read())
print('packages:', ' '.join(p['manifest']['version']+' '+p['digest'][:12] for p in r['packages'] if p['manifest']['id']=='native-postgres'), '| replaced:', ' '.join(k[:12]+'->'+v[:12] for k,v in r.get('replaced',{}).items()))"; }

echo "== the site as the walk left it (program $(sha256sum $OLD/adapters/native-postgres/native-postgres | cut -c1-12))"
echo "registry native-postgres: $(registry)"
echo "postgres-1 pinned to:     $(pins $OLD)"

echo "== the new program: native-postgres rebuilt, other bytes, the same version"
rm -rf "$NEW" "$NEW.built"; mkdir -p "$NEW" "$NEW.built"
cp "$OLD/kyubi" "$NEW/"
cp "$T/native-mqtt-in" "$T/native-postgres" "$NEW.built/"
printf '\0a newer build' >>"$NEW.built/native-postgres"
(cd /home/user/Kyubi-merge && python3 tools/package_adapters.py --only native-mqtt-in,native-postgres --built "$NEW.built" --out "$NEW/adapters" >/dev/null; echo "packaged the new program")
grep -A2 'native-postgres' "$NEW/adapters/catalog.toml" | grep digest

echo "== kyubi run with the new program, before the adapters are set (the first lines it says)"
"$NEW/kyubi" --config "$CONF" run >/tmp/upgrade-run1.log 2>&1 &
RUN=$!; sleep 12; kill $RUN; wait $RUN 2>/dev/null
grep -E "differs from the bundled" /tmp/upgrade-run1.log | head -3

echo "== kyubi adapters bundled --set native-mqtt-in,native-postgres (what every installer runs)"
"$NEW/kyubi" --config "$CONF" adapters bundled --set native-mqtt-in,native-postgres; echo "exit $?"
echo "registry native-postgres: $(registry)"
echo "postgres-1 pinned to:     $(pins $NEW)"

echo "== kyubi run again: no warning; the running output is the new object"
BEFORE=$($P -c "select count(*) from kyubi_evidence")
"$NEW/kyubi" --config "$CONF" run >/tmp/upgrade-run2.log 2>&1 &
RUN=$!; sleep 25
DIGEST=$(python3 -c "
import tomllib
r=tomllib.loads(open('$SITE/data/adapter-packages/installed.toml').read())
print([p['digest'] for p in r['packages'] if p['manifest']['id']=='native-postgres'][0])")
echo "running native-postgres processes:"; ps -eo args | grep -E "objects/[0-9a-f]+/native-postgres" | grep -v grep | sed -E 's|.*/objects/([0-9a-f]{12})[0-9a-f]*/.*|  object \1…|' | sort -u
echo "registry digest:  ${DIGEST:0:12}…"
kill $RUN; wait $RUN 2>/dev/null
echo "warnings this start: $(grep -c 'differs from the bundled' /tmp/upgrade-run2.log)"
AFTER=$($P -c "select count(*) from kyubi_evidence")
echo "rows in kyubi_evidence: $BEFORE before, $AFTER after"
grep -iE "postgres-1: (down|outage)" /tmp/upgrade-run2.log | head -3
