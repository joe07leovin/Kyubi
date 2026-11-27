# The box's role (an install profile), shared by the Linux and macOS install scripts. Rendered
# by tools/package_install.py: the choices are the install profiles this program carries
# (crates/kyubi-bin/profiles.toml), never a list of its own.
#
# kyubi_role_choices: one "key|title|about" per line. kyubi_choose_role sets KYUBI_CHOSEN:
#   KYUBI_ROLE set     -> that key, or refused when it is not a choice (exit 3, nothing changed)
#   an earlier install -> kept (the key in the install file), unless KYUBI_ROLE says otherwise
#   a terminal         -> asked, numbered, the default offered first
#   nobody to ask      -> the unattended default, said so
kyubi_role_choices() {
    cat <<'KYUBI_ROLES'
{role_choices}
KYUBI_ROLES
}

kyubi_role_known() {
    # One plain key only: a newline or a pattern character is never a role.
    case "$1" in
        '' | *[!a-z0-9-]*) return 1 ;;
    esac
    kyubi_role_choices | cut -d'|' -f1 | grep -qx -- "$1"
}

kyubi_choose_role() {
    installed_file="$1"
    if [ -n "${KYUBI_ROLE:-}" ]; then
        if kyubi_role_known "$KYUBI_ROLE"; then
            KYUBI_CHOSEN="$KYUBI_ROLE"
            return 0
        fi
        echo "Kyubi: KYUBI_ROLE=\"$KYUBI_ROLE\" is not a role of this package. Roles:" >&2
        kyubi_role_choices | cut -d'|' -f1 | sed 's/^/  /' >&2
        exit 3
    fi
    if [ -f "$installed_file" ]; then
        earlier=$(sed -n 's/^profile = "\([a-z0-9-]*\)"$/\1/p' "$installed_file" | head -n 1)
        if [ -n "$earlier" ] && kyubi_role_known "$earlier"; then
            KYUBI_CHOSEN="$earlier"
            return 0
        fi
    fi
    if [ -z "${KYUBI_NO_TTY:-}" ] && (: </dev/tty) 2>/dev/null && (: >/dev/tty) 2>/dev/null; then
        default_number=1
        number=0
        {
            echo
            echo "Kyubi · what will this box do?"
            echo
        } >/dev/tty
        while IFS='|' read -r key title about; do
            number=$((number + 1))
            [ "$key" = "{role_default}" ] && default_number=$number
            printf '  %s  %s · %s\n' "$number" "$title" "$about" >/dev/tty
        done <<KYUBI_LIST
$(kyubi_role_choices)
KYUBI_LIST
        tries=0
        while [ $tries -lt 5 ]; do
            tries=$((tries + 1))
            printf '\nChoose [%s]: ' "$default_number" >/dev/tty
            answer=""
            read -r answer </dev/tty || answer=""
            [ -z "$answer" ] && answer=$default_number
            case "$answer" in
                *[!0-9]*) ;;
                *)
                    if [ "$answer" -ge 1 ] && [ "$answer" -le "$number" ]; then
                        KYUBI_CHOSEN=$(kyubi_role_choices | sed -n "${answer}p" | cut -d'|' -f1)
                        return 0
                    fi
                    ;;
            esac
            echo "Type a number from 1 to $number." >/dev/tty
        done
        echo "Kyubi: no role chosen; nothing was changed." >&2
        exit 3
    fi
    KYUBI_CHOSEN="{role_unattended}"
    echo "Kyubi: no terminal and no KYUBI_ROLE; installed as {role_unattended}. Change it with KYUBI_ROLE=<role> and reinstall."
}

# The roles a choice carries (crates/kyubi-bin/profiles.toml).
kyubi_role_roles() {
    case "$1" in
{role_roles}
    esac
}

# Whether a choice serves the browser set-up (it carries the `{first_run_role}` role).
kyubi_role_opens_browser() {
    case " $(kyubi_role_roles "$1") " in
        *" {first_run_role} "*) return 0 ;;
        *) return 1 ;;
    esac
}

# The install file the program reads at start: only this profile's roles run.
kyubi_write_role() {
    printf '# The role this box was installed as; written by the installer.\n[install]\nprofile = "%s"\n' "$1" >"$2.tmp"
    chmod 0644 "$2.tmp"
    mv -f "$2.tmp" "$2"
}

# The adapters this build can install: one "card|group|packages|roles" per line, from
# connectors/*/card.toml (data). Packages and roles are space-separated.
kyubi_adapter_choices() {
    cat <<'KYUBI_ADAPTER_LIST'
{adapter_choices}
KYUBI_ADAPTER_LIST
}

# kyubi_choose_adapters <role> <kept-file>: sets KYUBI_ADAPTERS_CHOSEN, the package ids
# (space-separated) of the adapters to install:
#   KYUBI_ADAPTERS set -> those (card keys or package ids, comma-separated); an unknown one is
#                         refused (exit 3, nothing changed)
#   an earlier install -> the adapters it kept (the kept file), unless KYUBI_ADAPTERS says otherwise
#   otherwise          -> the role's adapters; a terminal may type another list
kyubi_choose_adapters() {
    role="$1"
    kept="$2"
    names=""
    if [ -n "${KYUBI_ADAPTERS+set}" ]; then
        names=$(printf '%s' "$KYUBI_ADAPTERS" | tr ',' ' ')
    elif [ -f "$kept" ]; then
        names=$(cat "$kept")
    else
        names=$(kyubi_adapter_choices | while IFS='|' read -r card group packages roles; do
            case " $roles " in (*" $role "*) printf '%s ' "$card" ;; esac
        done)
        if [ -z "${KYUBI_NO_TTY:-}" ] && (: </dev/tty) 2>/dev/null && (: >/dev/tty) 2>/dev/null; then
            {
                echo
                echo "Kyubi · adapters for this box (change them later with KYUBI_ADAPTERS=... and reinstall)"
                kyubi_adapter_choices | while IFS='|' read -r card group packages roles; do
                    printf '  %-22s %s\n' "$card" "$group"
                done
                printf '\nAdapters [%s]: ' "$names"
            } >/dev/tty
            answer=""
            read -r answer </dev/tty || answer=""
            [ -n "$answer" ] && names=$(printf '%s' "$answer" | tr ',' ' ')
        fi
    fi
    KYUBI_ADAPTERS_CHOSEN=""
    for name in $names; do
        case "$name" in
            *[!a-z0-9-]*) echo "Kyubi: \"$name\" is not an adapter of this package." >&2; exit 3 ;;
        esac
        found=""
        while IFS='|' read -r card group packages roles; do
            [ -z "$card" ] && continue
            if [ "$name" = "$card" ]; then
                found="$packages"
            else
                for package in $packages; do
                    [ "$name" = "$package" ] && found="$package"
                done
            fi
        done <<KYUBI_ADAPTER_READ
$(kyubi_adapter_choices)
KYUBI_ADAPTER_READ
        if [ -z "$found" ]; then
            echo "Kyubi: \"$name\" is not an adapter of this package. Adapters:" >&2
            kyubi_adapter_choices | cut -d'|' -f1 | sed 's/^/  /' >&2
            exit 3
        fi
        KYUBI_ADAPTERS_CHOSEN="$KYUBI_ADAPTERS_CHOSEN $found"
    done
    KYUBI_ADAPTERS_NAMES="$names"
}

# kyubi_install_adapters <program> <settings> <data> <user> <kept-file>: installs the chosen
# adapters this build ships (as root, then given to the service's account), unregisters the
# others unless a connection uses them, and keeps the list for the next upgrade.
# KYUBI_ADAPTERS_FAILED is 1 when any was not: the script then ends with a failure, after the
# box is otherwise set up.
kyubi_install_adapters() {
    list=""
    for package in $KYUBI_ADAPTERS_CHOSEN; do
        list="$list,$package"
    done
    KYUBI_ADAPTERS_FAILED=0
    if ! "$1/kyubi" --config "$2/kyubi.toml" adapters bundled --set "${list#,}"; then
        echo "Kyubi: some adapters were not installed or removed; see the lines above." >&2
        KYUBI_ADAPTERS_FAILED=1
    fi
    chown -R "$4:$4" "$3/adapter-packages" 2>/dev/null || true
    printf '%s\n' "$KYUBI_ADAPTERS_NAMES" >"$5.tmp" && mv -f "$5.tmp" "$5"
}
