#!/bin/bash
# What an interface in bash with a review in between would do, all of it by the command and its JSON. pac.sh install <names…> or pac.sh update. PICK: what to choose where there's a choice, SKIP: what the review turns down, ONLY: which updates are wanted.
set -euo pipefail; D=$(mktemp -d); trap 'rm -rf -- "$D"' EXIT; how=$1; shift; o=(--json --keep-going); names=("$@"); s() { simaur "$@" 2> "$D/err" || { c=$?; cat "$D/err" >&2; return $c; }; }
if [ "$how" = update ]; then
  u=$(s updates --json); jq -r '.updates[] | "update \(.name) \(.old) -> \(.new)\(if .moving then " moving" else "" end)\(if .ignored then " ignored" else "" end) \(.verdict)"' <<< "$u"; jq -r '.missing[] | "nobody has \(.)"' <<< "$u"
  mapfile -t names < <(jq -r --arg o " ${ONLY:-} " '.updates[] | select(.ignored | not) | .name as $n | select($o == "  " or ($o | contains(" \($n) "))) | .name' <<< "$u"); [ ${#names[@]} -gt 0 ] || exit 0; o+=(--asdeps)
else
  o+=(--rebuild); p=$(s plan "${o[@]}" "${names[@]}"); while IFS=$'\t' read -r need by all; do echo "choose for $need of $by: $all"; for n in ${PICK:-}; do [[ " $all " != *" $n "* ]] || o+=(--prefer "$n"); done; done < <(jq -r '.choices[] | [.need, .by, ([.from[].name] | join(" "))] | @tsv' <<< "$p")
fi
p=$(s fetch "${o[@]}" --history "${names[@]}" "$D/r")
jq -r '.left[] | "left out \(.name): \(.error.kind) \(.error.names | join(" "))"' <<< "$p"
# As a tree: what was asked for, and below it what that needs.
jq -r '.aur as $a | def t($b; $in): ($a[] | select(.base == $b)) as $r | "\($in)\([$r.packages[].name] | join(",")) \($r.version) \($r.verdict)", ($r.needs[] as $n | t($n; $in + "  ")); $a[] | select(any(.packages[]; .for == "asked")) | .base as $b | t($b; "")' <<< "$p"
jq -r 'if .repository == [] then empty else "from repositories: \([.repository[].name] | sort | join(" "))" end, (.remove[] | "removes \(.name) for \(.by)")' <<< "$p"
k=(); while IFS= read -r b; do
  grep -c "" "$D/r/$b/PKGBUILD" > /dev/null; jq -r --arg b "$b" '.aur[] | select(.base == $b) | "review \($b): \(.files | length) files, \(.history.count) commits, last by \(.history.changes[0].name), votes \(.about.NumVotes // "?")\(if .history.since then ", changes since \(.history.since.version): \(.history.since.diff | split("\n") | map(select(test("^[+-][^+-]"))) | length) lines" else "" end)"' <<< "$p"
  [[ " ${SKIP:-} " != *" $b "* ]] || k+=(--skip "$b"); done < <(jq -r '.aur[].base' <<< "$p")
c=0; simaur install --yes --replace --quiet --from "$D/r" --id "$(jq -r .id <<< "$p")" "${k[@]}" ${MORE:-} || c=$?; exit $c
