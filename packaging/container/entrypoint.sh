#!/bin/sh
# Start Kyubi with its settings. A mounted {settings}/kyubi.toml (a ConfigMap, a bind mount) is
# used as it is; otherwise one is written on the first start and kept on the settings folder.
set -e
config="${KYUBI_CONFIG:-{settings}/kyubi.toml}"
if [ ! -e "$config" ]; then
    # The edge id: KYUBI_EDGE_ID, else the container's name; lowercase letters, digits, hyphens.
    id=$(printf '%s' "${KYUBI_EDGE_ID:-$(hostname)}" | tr 'A-Z' 'a-z' | tr -c 'a-z0-9-' '-' \
        | cut -c1-64 | sed 's/^-*//; s/-*$//')
    [ -n "$id" ] || id=edge
    sed "s/{edge_id}/$id/" {program}/kyubi.toml.template > "$config"
fi
exec {program}/kyubi --config "$config" "$@"
