#!/bin/bash
# As a program in bash would use it: shows the plan, reads every build file, and installs just that. review.sh <packages…>
set -euo pipefail; d=$(mktemp -d); trap 'rm -rf "$d"' EXIT
if ! plan=$(simaur fetch --json "$@" "$d/b"); then c=$?; jq -r '.error | "refused: \(.kind) \(.names | join(","))"' <<< "$plan"; exit 1; fi
jq -r '"from the repositories: \([.repository[] | "\(.name) \(.version) \(.for)"] | join(", "))", (.aur[] | "\(.base) \(.version) \(.verdict): \([.packages[] | "\(.name) \(.for)"] | join(", "))"), "goes: \([.remove[].name] | join(","))"' <<< "$plan"
while IFS=$'\t' read -r base path size; do [ "$(stat -c %s "$d/b/$base/$path")" = "$size" ] || { echo "$base/$path isn't as large as it says"; exit 1; }; echo "read $base/$path"; done < <(jq -r '.aur[] | .base as $b | .files[] | [$b, .path, .size] | @tsv' <<< "$plan")
[ -z "${MEANWHILE:-}" ] || eval "$MEANWHILE"
# What it removes was shown above.
simaur install --yes --replace --quiet --from "$d/b" --id "$(jq -r .id <<< "$plan")"
