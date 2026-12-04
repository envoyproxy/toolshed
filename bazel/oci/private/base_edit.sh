#!/usr/bin/env bash
#
# Edit the system files of an OCI base image, as package and user management tools would, without
# running anything in the image.
#
# Reads `/etc/{passwd,group,shadow,gshadow,subuid,subgid}` and `/var/lib/dpkg/status` from the
# layers of the image, removes and adds the users and groups of the spec, adds the dpkg status of
# the packages, and writes a layer with the edited files, the new home directories, and whiteouts
# of the removed ones.
#
# Usage: base_edit.sh <image layout> <spec json> <output tar> [<deb control tar>...]
#
# Requires `JQ` and `TAR` (bsdtar).

set -euo pipefail
# Fail on errors in command substitutions too, where bash supports it (>= 4.4). Failures that
# matter are also propagated explicitly.
shopt -s inherit_errexit 2> /dev/null || :

LAYOUT="$1"
SPEC="$2"
OUT="$3"
shift 3
CONTROLS=("$@")

# Allocation ranges, as `adduser` uses them for system users and groups.
FIRST_SYSTEM_ID=100
LAST_SYSTEM_ID=999

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
ROOT="${WORK}/root"
mkdir -p "$ROOT"

fail () {
    echo "ERROR: $*" >&2
    exit 1
}

blob () {
    local digest="$1"
    echo "${LAYOUT}/blobs/${digest%%:*}/${digest#*:}"
}

# The image manifest. An index must have a single entry (ie a single platform image).
descriptor="$("$JQ" -c '.manifests | if length != 1 then error("expected a single manifest, got \(length)") else .[0] end' "${LAYOUT}/index.json")"
while [[ "$("$JQ" -r '.mediaType' <<< "$descriptor")" == *index* ]]; do
    descriptor="$("$JQ" -c '.manifests | if length != 1 then error("expected a single manifest, got \(length)") else .[0] end' "$(blob "$("$JQ" -r '.digest' <<< "$descriptor")")")"
done
MANIFEST="$(blob "$("$JQ" -r '.digest' <<< "$descriptor")")"

# Extract the files from the layers in order, so that each file is as it is in the image. For each
# layer, first apply its whiteouts (of the file, or of any of its parent directories, or opaque
# markers of its parent directories) to the files of the lower layers, then extract its files.
FILES=(etc/passwd etc/group etc/shadow etc/gshadow var/lib/dpkg/status)
# The sub id files are only edited (so read) for removals.
REMOVALS="$("$JQ" '[.remove_users, .remove_groups] | map(length) | add' "$SPEC")"
if [[ "$REMOVALS" != "0" ]]; then
    FILES+=(etc/subuid etc/subgid)
fi
# The paths in the image (for new homes and their parent directories): those of each layer, after
# applying its whiteouts to those of the lower layers.
PATHS="${WORK}/paths"
: > "$PATHS"

update_paths () {
    # update_paths <entries>: apply the whiteouts of the layer entries to the paths, and add the
    # other entries.
    if [[ ! -s "$1" ]]; then
        return
    fi
    awk '
        FNR == NR {
            n = split($0, parts, "/")
            name = parts[n]
            dir = (n > 1) ? substr($0, 1, length($0) - length(name)) : ""
            if (name == ".wh..wh..opq") {
                opaque[dir] = 1
            } else if (substr(name, 1, 4) == ".wh.") {
                deleted[dir substr(name, 5)] = 1
            } else {
                # The entry, and its parent directories (which unpacking it creates).
                path = ""
                for (i = 1; i <= n; i++) {
                    path = (i == 1) ? parts[i] : path "/" parts[i]
                    entries[path] = 1
                }
            }
            next
        }
        {
            for (path in deleted) {
                if ($0 == path || substr($0, 1, length(path) + 1) == path "/") next
            }
            for (dir in opaque) {
                if (dir == "" || substr($0, 1, length(dir)) == dir) next
            }
            print
        }
        END {
            for (entry in entries) print entry
        }' "$1" "$PATHS" | sort -u > "${PATHS}.new"
    mv "${PATHS}.new" "$PATHS"
}

# The symlinks in the image, kept as the paths are (whiteouts of each layer applied, and entries of
# each layer replacing those of the lower layers).
LINKS="${WORK}/links"
: > "$LINKS"

update_links () {
    # update_links <entries> <layer links>
    awk '
        FILENAME == ARGV[1] {
            n = split($0, parts, "/")
            name = parts[n]
            dir = (n > 1) ? substr($0, 1, length($0) - length(name)) : ""
            if (name == ".wh..wh..opq") {
                opaque[dir] = 1
            } else if (substr(name, 1, 4) == ".wh.") {
                deleted[dir substr(name, 5)] = 1
            } else {
                replaced[$0] = 1
            }
            next
        }
        FILENAME == ARGV[2] {
            links[$0] = 1
            next
        }
        {
            if ($0 in replaced) next
            for (path in deleted) {
                if ($0 == path || substr($0, 1, length(path) + 1) == path "/") next
            }
            for (dir in opaque) {
                if (dir == "" || substr($0, 1, length(dir)) == dir) next
            }
            print
        }
        END {
            for (link in links) print link
        }' "$1" "$2" "$LINKS" | sort -u > "${LINKS}.new"
    mv "${LINKS}.new" "$LINKS"
}

# The type and owner of the entries of each layer, in layer order (for the homes of removed users),
# as `E <path> <type> <uid>`, after the whiteouts of the layer, as `W <path>` (deleted) and
# `O <dir>` (opaque).
OWNERS="${WORK}/owners"
: > "$OWNERS"

update_owners () {
    # update_owners <entries> <layer mtree>
    awk '
        FILENAME == ARGV[1] {
            # The records are space separated: the paths that are looked up have no spaces, so
            # are not affected by one that has.
            if ($0 ~ /[ \t]/) next
            n = split($0, parts, "/")
            name = parts[n]
            dir = (n > 1) ? substr($0, 1, length($0) - length(name) - 1) : ""
            if (name == ".wh..wh..opq") {
                print "O", dir
            } else if (substr(name, 1, 4) == ".wh.") {
                print "W", ((dir == "") ? "" : dir "/") substr(name, 5)
            }
            next
        }
        /^#/ || NF == 0 {next}
        {
            name = $1; sub(/^\.\//, "", name); sub(/\/$/, "", name)
            type = ""; uid = ""
            for (i = 2; i <= NF; i++) {
                split($i, kv, "=")
                if (kv[1] == "type") type = kv[2]
                if (kv[1] == "uid") uid = kv[2]
            }
            if (name != "" && name != "." && type != "" && uid != "") print "E", name, type, uid
        }' "$1" "$2" >> "$OWNERS"
}

path_owner () {
    # path_owner <path>: the `<type> <uid>` of the (absolute) path in the image, or nothing where
    # the image has no entry of it (eg a directory that is only implied by the entries under it)
    awk -v path="${1#/}" '
        $1 == "W" && (path == $2 || index(path "/", $2 "/") == 1) {owner = ""}
        $1 == "O" && (NF == 1 || index(path, $2 "/") == 1) {owner = ""}
        # An entry that is not a directory replaces what was under its path.
        $1 == "E" && $3 != "dir" && index(path, $2 "/") == 1 {owner = ""}
        $1 == "E" && $2 == path {owner = $3 " " $4}
        END {print owner}' "$OWNERS"
}

not_dir_parent () {
    # not_dir_parent <path>: the first parent of the (absolute) path that has an entry in the image
    # that is not a directory, if any
    local path="" part found
    local -a parts
    IFS=/ read -ra parts <<< "${1#/}"
    unset 'parts[${#parts[@]}-1]'
    for part in "${parts[@]+"${parts[@]}"}"; do
        path="${path:+${path}/}${part}"
        found="$(path_owner "/${path}")"
        if [[ -n "$found" && "${found%% *}" != "dir" ]]; then
            echo "/${path}"
            return
        fi
    done
}

under_entry () {
    # under_entry <entries> <path>: whether a parent of the path is one of the entries
    awk -v path="$2" 'index(path, $0 "/") == 1 {found = 1} END {exit !found}' "$1"
}

prune_paths () {
    # prune_paths <entries> <paths>: remove the paths that are under one of the entries
    if [[ ! -s "$1" || ! -s "$2" ]]; then
        return
    fi
    awk '
        FNR == NR {
            entries[$0] = 1
            next
        }
        {
            n = split($0, parts, "/")
            path = ""
            for (i = 1; i < n; i++) {
                path = (i == 1) ? parts[i] : path "/" parts[i]
                if (path in entries) next
            }
            print
        }' "$1" "$2" > "$2.new"
    mv "$2.new" "$2"
}

whited_out () {
    # whited_out <entries> <file>: whether the layer entries delete the file of a lower layer
    local entries="$1" file="$2" path="" part
    local -a parts
    IFS=/ read -ra parts <<< "$file"
    for part in "${parts[@]}"; do
        if awk -v wh="${path}.wh.${part}" -v opq="${path}.wh..wh..opq" \
               '$0 == wh || $0 == opq {found = 1} END {exit !found}' \
               "$entries"; then
            return 0
        fi
        path="${path}${part}/"
    done
    return 1
}

# The state of each tracked path, as `<file> file|dir|deleted`: the last line of a path is its state in
# the image.
STATE="${WORK}/state"
: > "$STATE"

# The mode and owner of each tracked file, as `<file> <mode> <uid> <gid>` (or `<file> -` once
# deleted): the last line of a file is its metadata in the image.
META="${WORK}/meta"
: > "$META"

file_meta () {
    # file_meta <file> <default mode> <default uid> <default gid>: the metadata of the file in the
    # image, or the defaults.
    awk -v file="$1" -v defaults="$2 $3 $4" '
        $1 == file {meta = ($2 == "-") ? "" : $2 " " $3 " " $4}
        END {print (meta == "") ? defaults : meta}' "$META"
}

# Read lists into files first (not process substitution), so that failures stop the action.
"$JQ" -r '.layers[].digest' "$MANIFEST" > "${WORK}/layers"
[[ -s "${WORK}/layers" ]] || fail "No layers in the image"
while read -r digest; do
    layer="$(blob "$digest")"
    "$TAR" -tf "$layer" > "${WORK}/names"
    # The entries as paths in the image: `./home/`, `/home` and `home//` are all `home`.
    sed -E -e 's#/+#/#g' -e ':a' -e 's#(^|/)\./#\1#' -e 'ta' -e 's#^/##' -e 's#/$##' -e '/^\.?$/d' \
        "${WORK}/names" > "${WORK}/entries"
    # The type and owner of the entries of the layer, and its symlinks.
    "$TAR" -cf - --format=mtree --options '!all,type,uid,!use-set' "@${layer}" > "${WORK}/layer_mtree"
    # An entry that is not a directory (eg a file, or a symlink) replaces a directory of the lower
    # layers, with what is under it.
    awk '
        /^#/ || NF == 0 {next}
        {
            type = ""
            for (i = 2; i <= NF; i++) {
                if ($i ~ /^type=/) type = substr($i, 6)
            }
            if (type != "" && type != "dir") {
                name = $1; sub(/^\.\//, "", name); sub(/\/$/, "", name)
                print name
            }
        }' "${WORK}/layer_mtree" > "${WORK}/layer_not_dirs"
    prune_paths "${WORK}/layer_not_dirs" "$PATHS"
    prune_paths "${WORK}/layer_not_dirs" "$LINKS"
    update_paths "${WORK}/entries"
    awk '
        /^#/ || NF == 0 {next}
        {
            for (i = 2; i <= NF; i++) {
                if ($i == "type=link") {
                    name = $1; sub(/^\.\//, "", name); sub(/\/$/, "", name)
                    print name
                    break
                }
            }
        }' "${WORK}/layer_mtree" > "${WORK}/layer_links"
    if [[ -s "${WORK}/entries" ]]; then
        update_links "${WORK}/entries" "${WORK}/layer_links"
        update_owners "${WORK}/entries" "${WORK}/layer_mtree"
    fi
    # Only the files in this layer, by their names in it: bsdtar fails on a pattern that matches
    # nothing.
    INCLUDES=()
    for file in "${FILES[@]}"; do
        if whited_out "${WORK}/entries" "$file" || under_entry "${WORK}/layer_not_dirs" "$file"; then
            rm -f "${ROOT}/${file}"
            echo "${file} -" >> "$META"
            echo "${file} deleted" >> "$STATE"
        fi
        # The names of the file in the layer (eg `./etc/passwd`, or `/etc/passwd`): those that are
        # its path, as the entries are.
        awk -v file="$file" '
            {
                name = $0
                gsub(/\/+/, "/", name)
                while (name ~ /^\.\//) name = substr(name, 3)
                while ((i = index(name, "/./")) > 0) name = substr(name, 1, i) substr(name, i + 3)
                sub(/^\//, "", name)
            }
            name == file' "${WORK}/names" > "${WORK}/matches"
        # A directory at the path (`<file>/`, or only implied by entries under it) replaces the file
        # of a lower layer.
        if [[ -s "${WORK}/matches" ]]; then
            echo "${file} file" >> "$STATE"
        elif awk -v file="$file" 'index($0 "/", file "/") == 1 {found = 1} END {exit !found}' "${WORK}/entries"; then
            rm -rf "${ROOT:?}/${file}"
            echo "${file} dir" >> "$STATE"
        fi
        while read -r name; do
            INCLUDES+=(--include "$name")
        done < "${WORK}/matches"
    done
    if [[ "${#INCLUDES[@]}" -gt 0 ]]; then
        "$TAR" -xf "$layer" -C "$ROOT" "${INCLUDES[@]}"
        # Their numeric owners and octal modes, from the layer as mtree.
        "$TAR" -cf - --format=mtree --options '!all,type,uid,gid,mode,!use-set' \
                "${INCLUDES[@]}" "@${layer}" \
            | awk '
                /^#/ || NF == 0 {next}
                {
                    name = $1; sub(/^\.\//, "", name)
                    mode = ""; uid = ""; gid = ""
                    for (i = 2; i <= NF; i++) {
                        split($i, kv, "=")
                        if (kv[1] == "mode") mode = kv[2]
                        if (kv[1] == "uid") uid = kv[2]
                        if (kv[1] == "gid") gid = kv[2]
                    }
                    if (mode != "" && uid != "" && gid != "") print name, "0" mode, uid, gid
                }' >> "$META"
    fi
done < "${WORK}/layers"

for file in "${FILES[@]}"; do
    # A file under a symlinked directory is not in the layers at its path, and would be read as
    # absent (and replaced with only the new entries): reject these layouts.
    path=""
    IFS=/ read -ra parts <<< "$file"
    for part in "${parts[@]}"; do
        path="${path:+${path}/}${part}"
        if awk -v path="$path" '$0 == path {found = 1} END {exit !found}' "$LINKS"; then
            fail "${path} is a symlink in the image (${file} can not be edited)"
        fi
    done
    parent="$(not_dir_parent "/${file}")"
    if [[ -n "$parent" ]]; then
        fail "${parent#/} is not a directory in the image (${file} can not be edited)"
    fi
    if [[ "$(awk -v file="$file" '$1 == file {state = $2} END {print state}' "$STATE")" == "dir" ]]; then
        fail "${file} is a directory in the image"
    fi
    # The files are read and written: only regular files (never follow a link out of the image root).
    if [[ -L "${ROOT}/${file}" ]] || [[ -e "${ROOT}/${file}" && ! -f "${ROOT}/${file}" ]]; then
        fail "${file} is not a regular file in the image"
    fi
    mkdir -p "$(dirname "${ROOT}/${file}")"
    touch "${ROOT}/${file}"
    chmod u+rw "${ROOT}/${file}"
    # Entries are appended: make sure the last entry of the image is terminated.
    if [[ -s "${ROOT}/${file}" && "$(tail -c 1 "${ROOT}/${file}" | wc -l)" -eq 0 ]]; then
        echo >> "${ROOT}/${file}"
    fi
done

free_id () {
    # free_id <file>: the first system id that is not used (3rd field) in the passwd or group file
    awk -F: -v first="$FIRST_SYSTEM_ID" -v last="$LAST_SYSTEM_ID" '
        # Ids are compared as numbers (eg `0100` in the image is 100).
        $3 ~ /^[0-9]+$/ {used[$3 + 0] = 1}
        END {
            for (id = first; id <= last; id++) {
                if (!(id in used)) {print id; exit 0}
            }
            exit 1
        }' "$1" || fail "No free system id in ${1#"${ROOT}/"}"
}

has_entry () {
    # has_entry <file> <name>: whether the passwd or group file has an entry of the name
    awk -F: -v name="$2" '$1 == name {found = 1} END {exit !found}' "$1"
}

id_used () {
    # id_used <file> <id>: whether the passwd or group file has an entry with the id
    awk -F: -v id="$2" '$3 ~ /^[0-9]+$/ && $3 + 0 == id + 0 {found = 1} END {exit !found}' "$1"
}

# Days since the epoch for new shadow entries. Use those of `root`, so that the output only depends
# on the image.
LASTCHG="$(awk -F: '$1 == "root" {print $3}' "${ROOT}/etc/shadow")"

add_group () {
    # add_group <name> [<gid>]
    local name="$1" gid="${2:-}"
    if has_entry "${ROOT}/etc/group" "$name"; then
        fail "Group ${name} exists in the image"
    fi
    if [[ -z "$gid" ]]; then
        gid="$(free_id "${ROOT}/etc/group")" || return 1
    elif id_used "${ROOT}/etc/group" "$gid"; then
        fail "Group id ${gid} (${name}) is used in the image"
    fi
    echo "${name}:x:${gid}:" >> "${ROOT}/etc/group"
    echo "${name}:!::" >> "${ROOT}/etc/gshadow"
    echo "$gid"
}

group_id () {
    # group_id <name>
    awk -F: -v name="$1" '$1 == name {print $3}' "${ROOT}/etc/group"
}

valid () {
    # valid <what> <value> <regex>
    if [[ ! "$2" =~ $3 ]]; then
        fail "Invalid ${1}: ${2}"
    fi
}

NAME_RE='^[a-z_][-a-z0-9_]*$'
# Canonical decimal ids (no leading zeros), as they are compared and written.
ID_RE='^(0|[1-9][0-9]*)$'
PATH_RE='^/[A-Za-z0-9._/+-]*[A-Za-z0-9._+-]$'

in_image () {
    # in_image <path>: whether the (absolute) path is in the image
    awk -v path="${1#/}" '$0 == path {found = 1} END {exit !found}' "$PATHS"
}

through_link () {
    # through_link <path>: the first component of the (absolute) path that is a symlink in the
    # image (the path itself included), if any
    local path="" part
    local -a parts
    IFS=/ read -ra parts <<< "${1#/}"
    for part in "${parts[@]}"; do
        path="${path:+${path}/}${part}"
        if awk -v path="$path" '$0 == path {found = 1} END {exit !found}' "$LINKS"; then
            echo "/${path}"
            return
        fi
    done
}

drop_entry () {
    # drop_entry <file> <name>: remove the entries of the name (1st field) from the file
    awk -F: -v name="$2" '$1 != name' "${ROOT}/$1" > "${WORK}/edited"
    cat "${WORK}/edited" > "${ROOT}/$1"
}

drop_member () {
    # drop_member <file> <name> <field>...: remove the name from the comma separated lists of the
    # fields of each entry of the file
    local file="$1" name="$2"
    shift 2
    awk -F: -v OFS=: -v name="$name" -v fields="$*" '
        BEGIN {nfields = split(fields, field, " ")}
        {
            for (f = 1; f <= nfields; f++) {
                if (field[f] > NF) continue
                n = split($(field[f]), members, ",")
                list = ""
                changed = 0
                for (i = 1; i <= n; i++) {
                    if (members[i] == name) {
                        changed = 1
                        continue
                    }
                    list = (list == "") ? members[i] : list "," members[i]
                }
                # Only rewrite an entry that has the member, so that the others are kept as they are.
                if (changed) $(field[f]) = list
            }
            print
        }' "${ROOT}/${file}" > "${WORK}/edited"
    cat "${WORK}/edited" > "${ROOT}/${file}"
}

canon_id () {
    # canon_id <id>: the decimal id without leading zeros (ids are compared as strings, as they can
    # be larger than the shell or awk can count)
    local id="$1"
    while [[ "$id" == 0?* ]]; do
        id="${id#0}"
    done
    echo "$id"
}

same_id () {
    # same_id <id> <id>: whether both are the same (decimal) id
    [[ "$1" =~ ^[0-9]+$ && "$2" =~ ^[0-9]+$ && "$(canon_id "$1")" == "$(canon_id "$2")" ]]
}

entries () {
    # entries <file> <name>: the number of entries of the name in the file
    awk -F: -v name="$2" '$1 == name {n++} END {print n + 0}' "${ROOT}/$1"
}

primary_of () {
    # primary_of <gid>: the first user that has the group id as its primary group, if any
    awk -F: -v gid="$(canon_id "$1")" '
        function canon(id) {sub(/^0+/, "", id); return (id == "") ? "0" : id}
        gid ~ /^[0-9]+$/ && $4 ~ /^[0-9]+$/ && canon($4) == gid {print $1; exit}' "${ROOT}/etc/passwd"
}

clean_path () {
    # clean_path <path>: the absolute path without repeated or trailing separators, or `.`
    # components
    local path="$1"
    while [[ "$path" == *//* ]]; do
        path="${path//\/\//\/}"
    done
    while [[ "${path}/" == */./* ]]; do
        path="${path}/"
        path="${path//\/.\//\/}"
    done
    while [[ "$path" == ?*/ ]]; do
        path="${path%/}"
    done
    echo "$path"
}

removable () {
    # removable <what> <path> <type> <uid>: fail unless the (absolute) path can be removed from the
    # image, as the file or directory of the user that is removed
    local what="$1" path="$2" type="$3" uid="$4" link parent found owner
    link="$(through_link "$path")"
    if [[ -n "$link" ]]; then
        fail "${what} (${path}) can not be removed: ${link} is a symlink in the image"
    fi
    # The parents are directories (a later layer can replace one with a file).
    parent="$(not_dir_parent "$path")"
    if [[ -n "$parent" ]]; then
        fail "${what} (${path}) can not be removed: ${parent} is not a directory in the image"
    fi
    found="$(path_owner "$path")"
    if [[ "${found%% *}" != "$type" ]]; then
        fail "${what} (${path}) can not be removed: it is not a ${type} entry of the image layers (${found:-no entry})"
    fi
    owner="${found#* }"
    if ! same_id "$owner" "$uid"; then
        fail "${what} (${path}) can not be removed: it is not owned by the user (${owner})"
    fi
}

# The sub id files as they are in the image: they are only added to the layer if a removal changes
# them.
if [[ "$REMOVALS" != "0" ]]; then
    cp "${ROOT}/etc/subuid" "${WORK}/subuid"
    cp "${ROOT}/etc/subgid" "${WORK}/subgid"
fi

# Removed users, as `userdel` (and `userdel --remove`, with `"remove_home": true`) removes them:
# the user, its memberships and sub ids, and its group (of the same name) if that has no other
# use. They are removed first, so that their names and ids can be used by those that are added.
#
# The homes and mail spools to remove, as `<name>:<uid>:<home>`, are checked once all of the users
# are removed (so that the order of the removals does not matter).
: > "${WORK}/remove_homes"
"$JQ" -c '(.remove_users // [])[]' "$SPEC" > "${WORK}/remove_users"
while read -r user; do
    name="$("$JQ" -r '.name' <<< "$user")"
    valid "user name" "$name" "$NAME_RE"
    remove_home="$("$JQ" -r 'if has("remove_home") then .remove_home else false end' <<< "$user")"
    if [[ "$remove_home" != "true" && "$remove_home" != "false" ]]; then
        fail "Invalid remove_home of ${name}: ${remove_home}"
    fi
    case "$(entries etc/passwd "$name")" in
        0) fail "User ${name} (to remove) is not in the image" ;;
        1) ;;
        *) fail "User ${name} (to remove) has more than one entry in the image" ;;
    esac
    user_entry="$(awk -F: -v name="$name" '$1 == name {print $3 ":" $4 ":" $6}' "${ROOT}/etc/passwd")"
    IFS=: read -r uid gid home <<< "$user_entry"
    for file in etc/passwd etc/shadow etc/subuid etc/subgid; do
        drop_entry "$file" "$name"
    done
    drop_member etc/group "$name" 4
    # The administrators and the members.
    drop_member etc/gshadow "$name" 3 4
    # Its group, unless it is the primary group of another user, or has other members.
    case "$(entries etc/group "$name")" in
        0) ;;
        1)
            group_entry="$(awk -F: -v name="$name" '$1 == name {print $3 ":" $4}' "${ROOT}/etc/group")"
            IFS=: read -r group_gid members <<< "$group_entry"
            other="$(primary_of "$gid")"
            if same_id "$group_gid" "$gid" && [[ -z "$other" && -z "$members" ]]; then
                drop_entry etc/group "$name"
                drop_entry etc/gshadow "$name"
            fi
            ;;
        *) fail "Group ${name} (of the user to remove) has more than one entry in the image" ;;
    esac
    if [[ "$remove_home" == "true" ]]; then
        echo "${name}:${uid}:${home}" >> "${WORK}/remove_homes"
    fi
done < "${WORK}/remove_users"

# The homes of the users that remain, to compare (userdel also compares them as paths: a home that
# is another path to a removed home, through a symlink, is not found).
: > "${WORK}/homes"
if [[ -s "${WORK}/remove_homes" ]]; then
    awk -F: '{print $1 ":" $6}' "${ROOT}/etc/passwd" > "${WORK}/passwd_homes"
    while IFS=: read -r other home; do
        if [[ "$home" != /* ]]; then
            continue
        fi
        if [[ "/${home}/" == */../* ]]; then
            fail "Homes can not be removed: the home of ${other} (${home}) is not a canonical path"
        fi
        echo "${other}:$(clean_path "$home")" >> "${WORK}/homes"
    done < "${WORK}/passwd_homes"
fi

# The paths (not absolute) of the homes and mail spools that are removed. They are only removed
# where that is safe: `userdel` removes what it can and warns, which a build can not.
REMOVED=()
while IFS=: read -r name uid home; do
    # The mail spool, a file of the user, where it is in the image.
    for spool in "/var/mail/${name}" "/var/spool/mail/${name}"; do
        if in_image "$spool"; then
            removable "Mail spool of ${name}" "$spool" file "$uid"
            REMOVED+=("${spool#/}")
        fi
    done
    # The home, a directory of the user, if it is in the image.
    if [[ ! "$home" =~ $PATH_RE || "$home" == *//* || "/${home}/" == */./* || "/${home}/" == */../* ]]; then
        fail "Home of ${name} can not be removed (not a canonical absolute path, other than /): ${home}"
    fi
    link="$(through_link "$home")"
    if [[ -n "$link" ]]; then
        fail "Home of ${name} (${home}) can not be removed: ${link} is a symlink in the image"
    fi
    if ! in_image "$home"; then
        continue
    fi
    other="$(awk -F: -v home="$home" 'index($2 "/", home "/") == 1 {print $1; exit}' "${WORK}/homes")"
    if [[ -n "$other" ]]; then
        fail "Home of ${name} (${home}) can not be removed: it is, or contains, the home of ${other}"
    fi
    for file in "${FILES[@]}"; do
        if [[ "/${file}" == "${home}/"* ]]; then
            fail "Home of ${name} (${home}) can not be removed: it contains /${file}"
        fi
    done
    removable "Home of ${name}" "$home" dir "$uid"
    REMOVED+=("${home#/}")
done < "${WORK}/remove_homes"

# Removed groups, as `groupdel` removes them.
"$JQ" -r '(.remove_groups // [])[]' "$SPEC" > "${WORK}/remove_groups"
while read -r name; do
    valid "group name" "$name" "$NAME_RE"
    case "$(entries etc/group "$name")" in
        0) fail "Group ${name} (to remove) is not in the image" ;;
        1) ;;
        *) fail "Group ${name} (to remove) has more than one entry in the image" ;;
    esac
    other="$(primary_of "$(group_id "$name")")"
    if [[ -n "$other" ]]; then
        fail "Group ${name} can not be removed: it is the primary group of ${other}"
    fi
    drop_entry etc/group "$name"
    drop_entry etc/gshadow "$name"
done < "${WORK}/remove_groups"

# The removed paths are no longer in the image. A path within another removed path is removed with
# it (a whiteout within a whiteout is not unpacked the same everywhere).
WHITEOUTS=()
for path in "${REMOVED[@]+"${REMOVED[@]}"}"; do
    within=0
    for other in "${REMOVED[@]}"; do
        if [[ "$path" == "${other}/"* ]]; then
            within=1
        fi
    done
    if [[ "$within" == 0 ]]; then
        WHITEOUTS+=("$path")
    fi
    awk -v path="$path" '$0 != path && index($0, path "/") != 1' "$PATHS" > "${PATHS}.new"
    mv "${PATHS}.new" "$PATHS"
done

# Groups
"$JQ" -c '.groups[]' "$SPEC" > "${WORK}/groups"
while read -r group; do
    valid "group name" "$("$JQ" -r '.name' <<< "$group")" "$NAME_RE"
    if [[ -n "$("$JQ" -r '.gid // empty' <<< "$group")" ]]; then
        valid "gid" "$("$JQ" -r '.gid' <<< "$group")" "$ID_RE"
    fi
    add_group "$("$JQ" -r '.name' <<< "$group")" "$("$JQ" -r '.gid // empty' <<< "$group")" > /dev/null
done < "${WORK}/groups"

# Users. A user with `"group": true` gets a group of the same name, with the same id if it is free
# (as `adduser --system --group`).
HOMES=()
"$JQ" -c '.users[]' "$SPEC" > "${WORK}/users"
while read -r user; do
    name="$("$JQ" -r '.name' <<< "$user")"
    uid="$("$JQ" -r '.uid // empty' <<< "$user")"
    home="$("$JQ" -r '.home // "/home/\(.name)"' <<< "$user")"
    shell="$("$JQ" -r '.shell // "/usr/sbin/nologin"' <<< "$user")"
    gecos="$("$JQ" -r '.gecos // ""' <<< "$user")"
    valid "user name" "$name" "$NAME_RE"
    valid "home of ${name} (an absolute path, other than /)" "$home" "$PATH_RE"
    valid "shell of ${name}" "$shell" "$PATH_RE"
    for path in "$home" "$shell"; do
        # Canonical paths only: no repeated separators, or `.` / `..` components.
        if [[ "$path" == *//* || "/${path}/" == */./* || "/${path}/" == */../* ]]; then
            fail "Invalid path of ${name} (not canonical): ${path}"
        fi
    done
    if [[ "$gecos" == *:* || "$gecos" == *$'\n'* ]]; then
        fail "Invalid gecos of ${name}: ${gecos}"
    fi
    for field in uid gid; do
        if [[ -n "$("$JQ" -r ".${field} // empty" <<< "$user")" ]]; then
            valid "${field} of ${name}" "$("$JQ" -r ".${field}" <<< "$user")" "$ID_RE"
        fi
    done
    if [[ -n "$("$JQ" -r '.home_mode // empty' <<< "$user")" ]]; then
        valid "home_mode of ${name}" "$("$JQ" -r '.home_mode' <<< "$user")" '^0?[0-7]{3}$'
    fi
    if has_entry "${ROOT}/etc/passwd" "$name"; then
        fail "User ${name} exists in the image"
    fi
    # A home through a symlinked directory would be created (or changed) through the link.
    link="$(through_link "$home")"
    if [[ -n "$link" ]]; then
        fail "Home of ${name} (${home}) is through a symlink in the image: ${link}"
    fi
    parent="$(not_dir_parent "$home")"
    if [[ -n "$parent" ]]; then
        fail "Home of ${name} (${home}) is in ${parent}, which is not a directory in the image"
    fi
    if [[ -z "$uid" ]]; then
        uid="$(free_id "${ROOT}/etc/passwd")" || exit 1
    elif id_used "${ROOT}/etc/passwd" "$uid"; then
        fail "User id ${uid} (${name}) is used in the image"
    fi
    if [[ "$("$JQ" -r '.group // false' <<< "$user")" == "true" ]]; then
        if id_used "${ROOT}/etc/group" "$uid"; then
            gid="$(add_group "$name")" || exit 1
        else
            gid="$(add_group "$name" "$uid")" || exit 1
        fi
    else
        gid="$("$JQ" -r '.gid // empty' <<< "$user")"
        if [[ -z "$gid" ]]; then
            gid="$(group_id "$("$JQ" -r '.primary_group // "nogroup"' <<< "$user")")"
        fi
        [[ -n "$gid" ]] || fail "No group for user ${name}"
    fi
    echo "${name}:x:${uid}:${gid}:${gecos}:${home}:${shell}" >> "${ROOT}/etc/passwd"
    echo "${name}:*:${LASTCHG}:0:99999:7:::" >> "${ROOT}/etc/shadow"
    if [[ "$("$JQ" -r 'if has("create_home") then .create_home else true end' <<< "$user")" == "true" ]]; then
        # A whiteout and a new entry of the same path in a layer is not unpacked the same everywhere.
        for path in "${REMOVED[@]+"${REMOVED[@]}"}"; do
            if [[ "${home}/" == "/${path}/"* ]]; then
                fail "Home of ${name} (${home}) is removed (/${path}) in this layer: add it in another"
            fi
        done
        HOMES+=("${home}:${uid}:${gid}:$("$JQ" -r '.home_mode // "0750"' <<< "$user")")
    fi
done < "${WORK}/users"

# dpkg status: add (or replace) the entry of each package, from its control file, as installed.
STATUS=0
for control in "${CONTROLS[@]+"${CONTROLS[@]}"}"; do
    STATUS=1
    mkdir -p "${WORK}/control"
    name="$("$TAR" -tf "$control" | awk '($0 == "control" || $0 == "./control") && !found {print; found = 1}')"
    [[ -n "$name" ]] || fail "No control file in ${control}"
    "$TAR" -xf "$control" -C "${WORK}/control" --include "$name"
    if [[ -L "${WORK}/control/control" || ! -f "${WORK}/control/control" ]]; then
        fail "The control file of ${control} is not a regular file"
    fi
    entry="$(awk '{print} /^Package:/ {print "Status: install ok installed"}' "${WORK}/control/control" | sed -e '/^$/d')"
    package="$(awk '/^Package:/ {print $2}' <<< "$entry")"
    arch="$(awk '/^Architecture:/ {print $2}' <<< "$entry")"
    awk -v RS= -v ORS='\n\n' -v package="$package" -v arch="$arch" '
        {
            p = ""; a = ""
            n = split($0, lines, "\n")
            for (i = 1; i <= n; i++) {
                if (lines[i] ~ /^Package: /) p = substr(lines[i], 10)
                if (lines[i] ~ /^Architecture: /) a = substr(lines[i], 15)
            }
            if (p == package && (a == arch || a == "all" || arch == "all")) next
            print
        }' "${ROOT}/var/lib/dpkg/status" > "${WORK}/status"
    printf '%s\n\n' "$entry" >> "${WORK}/status"
    mv "${WORK}/status" "${ROOT}/var/lib/dpkg/status"
    rm -rf "${WORK}/control"
done

# The layer: the edited files, with their mode and owner in the image (or the defaults), the new
# homes, and any of their parent directories that are not in the image, and whiteouts of the
# removed homes and mail spools. Directories that are in the image are left as they are.
SHADOW_GID="$(group_id shadow)"
SHADOW_GID="${SHADOW_GID:-0}"
MTREE="${WORK}/mtree"

new_dirs () {
    # new_dirs <path>: the parent directories of the path that are not in the image, as root dirs
    local parent
    parent="$(dirname "$1")"
    while [[ "$parent" != "/" ]]; do
        if ! in_image "$parent"; then
            echo ".${parent} type=dir uid=0 gid=0 mode=0755 time=0"
        fi
        parent="$(dirname "$parent")"
    done
}

layer_file () {
    # layer_file <file> <default mode> <default uid> <default gid>
    local mode uid gid
    read -r mode uid gid <<< "$(file_meta "$@")"
    new_dirs "/$1"
    echo "./$1 type=file uid=${uid} gid=${gid} mode=${mode} time=0 contents=${ROOT}/$1"
}

{
    echo "#mtree"
    if [[ "$("$JQ" '[.users, .groups] | map(length) | add' "$SPEC")" != "0" ]]; then
        layer_file etc/passwd 0644 0 0
        layer_file etc/group 0644 0 0
        layer_file etc/shadow 0640 0 "$SHADOW_GID"
        layer_file etc/gshadow 0640 0 "$SHADOW_GID"
    elif [[ "$REMOVALS" != "0" ]]; then
        # With only removals, only the files that are in the image (as `userdel`).
        if in_image /etc/passwd; then layer_file etc/passwd 0644 0 0; fi
        if in_image /etc/group; then layer_file etc/group 0644 0 0; fi
        if in_image /etc/shadow; then layer_file etc/shadow 0640 0 "$SHADOW_GID"; fi
        if in_image /etc/gshadow; then layer_file etc/gshadow 0640 0 "$SHADOW_GID"; fi
    fi
    if [[ "$REMOVALS" != "0" ]]; then
        for file in subuid subgid; do
            if ! cmp -s "${WORK}/${file}" "${ROOT}/etc/${file}"; then
                layer_file "etc/${file}" 0644 0 0
            fi
        done
    fi
    : > "${WORK}/whiteout"
    for path in "${WHITEOUTS[@]+"${WHITEOUTS[@]}"}"; do
        dir="$(dirname "$path")/"
        echo "./${dir#./}.wh.$(basename "$path") type=file uid=0 gid=0 mode=0644 time=0 contents=${WORK}/whiteout"
    done
    if [[ "$STATUS" == 1 ]]; then
        layer_file var/lib/dpkg/status 0644 0 0
    fi
    # New homes (those in the image are left as they are, as `adduser` does), and their parents
    # that are not in the image or another home.
    HOME_DIRS="$(printf '%s\n' "${HOMES[@]+"${HOMES[@]}"}" | cut -d: -f1)"
    for entry in "${HOMES[@]+"${HOMES[@]}"}"; do
        IFS=: read -r home uid gid mode <<< "$entry"
        if ! in_image "$home"; then
            echo ".${home} type=dir uid=${uid} gid=${gid} mode=${mode} time=0"
        fi
        new_dirs "$home" | while read -r dir rest; do
            if ! awk -v path="${dir#.}" '$0 == path {found = 1} END {exit !found}' <<< "$HOME_DIRS"; then
                echo "${dir} ${rest}"
            fi
        done
    done
} | sort -u -k1,1 > "$MTREE"

"$TAR" --create --file "$OUT" --format=pax "@${MTREE}"
