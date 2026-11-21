#!/bin/sh
# Remove Kyubi from this Mac: the daemon, the program and the command. The data, settings and
# logs stay unless --delete-data is given. Run with sudo.
set -e
if [ "$(id -u)" != 0 ]; then
    echo "Run with sudo: sudo \"$0\"" >&2
    exit 1
fi
if [ -x "{program}/kyubi" ]; then
    "{program}/kyubi" service uninstall || true
fi
rm -f "{command}"
rm -rf "{program}"
pkgutil --forget {identifier} >/dev/null 2>&1 || true
for key in $(printf '%s\n' "{role_keys}"); do
    pkgutil --forget "{identifier}.role.$key" >/dev/null 2>&1 || true
done
if [ "${1:-}" = "--delete-data" ]; then
    rm -rf "{data}" "{settings}" "{logs}"
    echo "Kyubi removed, with its data, settings and logs."
else
    echo "Kyubi removed. Kept: {data} (sealed log), {settings}, {logs}."
fi
