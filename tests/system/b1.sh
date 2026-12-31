# Packages that are only built: what a script gets, and that it can install in between whatever has to be there. Nothing here becomes root but the script itself.
. /t/lib.sh; id u > /dev/null 2>&1 || useradd -m u; apart; start "$WITH"; D=/root/out; [ -z "${USER_:-}" ] || { AS="bash /t/as_u.sh"; D=/home/u/out; }
KEEPS="made\|sources"; B="simaur build"; clean() { rm -rf -- "${D:?}"; }
own o-first 1-1 0
# What of its answer Python says: j <name> <code> <expression> <command…>
j() { local name=$1 want=$2 what=$3; shift 3; t "$name" "$want" "$@"; is "  $what" "$(${AS:-} "$@" --json 2> /tmp/err < /dev/null | tee /tmp/json | jq_ "$what")" "${IS:-True}"; [ -z "${SEE:-}" ] || cat /tmp/json; }
jq_() { python3 -Ic 'import json, sys; j = json.load(sys.stdin); e = j["error"] and (j["error"]["kind"], *j["error"]["names"]); has = " ".join(sorted(p["name"] for p in j["packages"])); print(eval(sys.argv[1]))' "$1"; }
# What a script does with it, until it's done: TURNS is how often it had to ask.
all() { local c l f; for TURNS in 1 2 3 4 5 6 7 8 9; do ${AS:-} $B --json "$@" > /tmp/json 2> /tmp/err < /dev/null; c=$?; cat /tmp/err; l=$(jq_ '" ".join(j["lacks"])' < /tmp/json); f=$(jq_ '" ".join(p["file"] for p in j["packages"])' < /tmp/json)
  [ -z "$l" ] || pacman -S --noconfirm --needed --asdeps $l || return 90; [ -z "$f" ] || yes | pacman -U $f || return 91; [ $c = 17 ] || return $c; done; return 99; }
it() { local name=$1 want=$2 c; shift 2; all "$@" > /tmp/all; c=$?; check "$name" "$want" "$c" "$(cat /tmp/all)"; }
echo "--- one"
NOT=f-ok SAYS="built: f-ok" t "a package" 0 $B f-ok $D; is "it's there" "$(cd $D; echo *)" "f-ok-1-1-any.pkg.tar.zst packages.json"; is "it's one" "$(pacman -Qp $D/*.zst)" "f-ok 1-1"; is "whose it is" "$(stat -c %U $D/*.zst)" "$([ -n "${USER_:-}" ] && echo u || echo root)"
NEVER="building" SAYS="built: f-ok" t "it isn't built once more" 0 $B f-ok $D; j "what others get" 0 'has == "f-ok" and e is None and j["lacks"] == [] and [j["packages"][0][k] for k in ("version", "base", "for", "verdict", "file")] == ["1-1", "f-ok", "asked", "safe", "'$D'/f-ok-1-1-any.pkg.tar.zst"]' $B f-ok $D
j "some of it" 4 'has == "f-ok" and e == ("missing", "f-none") and j["left"][0]["name"] == "f-none"' $B -k f-none f-ok $D
is "the same is in the folder" "$(cmp /tmp/json $D/packages.json && echo same)" same; is "and that's its sum" "$(jq_ 'j["packages"][0]["sum"]' < /tmp/json)" "$(sha256sum < $D/f-ok-1-1-any.pkg.tar.zst | cut -d' ' -f1)"
yes | pacman -U $D/*.zst > /dev/null 2>&1; j "there's nothing to do any more" 0 'has == "" and j["current"] == ["f-ok"]' $B f-ok $D; j "unless it's wanted" 0 'has == "f-ok"' $B --rebuild f-ok $D/2 2> /dev/null; drop f-ok; clean
echo "--- what can't be"
SAYS="packages not found: f-none" t "nobody has it" 4 $B f-none $D; SAYS="not found: tree" t "a repository's isn't built" 4 $B tree $D; j "nor is what's unsafe" 5 'e == ("unsafe", "f-danger") and has == ""' $B f-danger $D; HAS= t "if that isn't allowed" 0 $B --unsafe f-danger f-danger $D; clean
mkdir $D; touch $D/mine; [ -z "${USER_:-}" ] || chown -R u $D; SAYS="isn't an empty folder" t "a folder with something in it" 1 $B f-ok $D; is "that's still all" "$(ls -A $D)" mine; clean
j "without the AUR" 7 'e[0] in ("server", "offline")' env https_proxy=http://127.0.0.1:9 $B f-ok $D; t "no folder" 2 $B f-ok; t "no names" 2 $B --from /tmp/x; clean
mine() { python3 -I /t/repo.py make /srv/mine "$1" "$2" 0 && cp /srv/own/own.db.tar.gz /var/lib/pacman/sync/own.db && pacman -U --noconfirm "/srv/mine/$1-$2"*.zst > /dev/null 2>&1; }; found() { ${AS:-} simaur updates --json 2> /dev/null | python3 -Ic 'import json, sys; j = json.load(sys.stdin); print(*(u["name"] for u in j["updates"]), "|", *j["missing"], "|", *j["unchecked"])'; }
touch /tmp/aur-off; mine f-ok 0-1; mine z-mine 1-1; is "only VAUR answers: what it knows is found" "$(found)" "f-ok | | z-mine"; j "and built" 7 'has == "f-ok" and [(l["name"], l["error"]["kind"]) for l in j["left"]] == [("f-none", "offline")]' $B -k f-ok f-none $D; j "not without what can't be told" 7 'e == ("offline",) and has == ""' $B f-ok f-none $D; drop f-ok; j "what's installed is good enough" 0 'e is None and has == "" and j["current"] == j["unchecked"] == ["z-mine"]' $B z-mine $D; j "but not to be built anew" 7 'e == ("offline",)' $B --rebuild z-mine $D
SAYS="couldn't connect" t "nobody knows of any" 7 simaur updates; rm /tmp/aur-off; is "and they're all known again" "$(found)" "| z-mine |"; SAYS="packages not found: z-mine" t "one that's installed, but not from the AUR" 4 $B z-mine $D; drop z-mine; clean
j "one that fails, and one that needs it" 8 'has == "f-ok" and e == ("build", "f-fail") and [(p["name"], p["error"]["why"]) for p in j["failed"]] == [("f-fail", "failed"), ("f-needs-fail", "needs")]' $B f-fail f-needs-fail f-ok $D; SAYS="building f-fail" NEVER="building f-ok" t "it's tried again" 8 $B f-fail f-needs-fail f-ok $D; clean
echo "--- several that need each other"
HAS="f-dep f-lib tree" NOT="$([ -z "$WITH" ] || echo f-tool)" it "installed in between" 0 f-dep $D; is "how often" $TURNS $([ -n "$WITH" ] && echo 2 || echo 3); is "once more there's nothing" "$(${AS:-} $B --json f-dep $D 2> /dev/null | jq_ 'has')" ""
drop f-dep f-lib; drop f-tool; drop tree; clean; HAS="f-split f-split-doc" it "two of one recipe" 0 f-split $D; drop f-split; clean
own o-lib 1-1 0; aur <<'P'
add('z-1', p('z-1', more='depends=(o-lib)')); add('z-2', p('z-2', more='makedepends=(z-1)')); add('z-3', p('z-3', more='depends=(z-2)\nmakedepends=(tree)')); add('z-side', p('z-side', build='echo z-side is built')); add('z-last', p('z-last', more='depends=(z-3 z-side)')); add('z-bad', p('z-bad', build='echo z-bad is tried; false'))
P
HAS="z-last z-3 z-side o-lib" NOT=z-bad it "a long line of them, and one that fails" 8 z-last z-bad $D; is "how often" $TURNS $([ -n "$WITH" ] && echo 2 || echo 5); drop z-last; drop z-3; drop z-2; drop z-1; drop z-side; drop o-lib tree
rm -rf $D/z-side*; echo x >> $D/z-last*.zst; [ -n "$WITH" ] || pacman -S --noconfirm o-lib tree > /dev/null 2>&1
all z-last z-bad $D > /tmp/all; is "only what's gone or isn't the same is built again" "$(grep -o "building z-[a-z0-9]*" /tmp/all | sort -u | xargs)" "building z-bad building z-last building z-side"; [ -n "$WITH" ] || is "what fails only once" "$(grep -c "z-bad is tried" /tmp/all)" 1; drop z-last; drop z-3; drop z-2; drop z-1; drop z-side; drop o-lib tree; clean
echo "--- what a script has read"
P=/tmp/plan; f() { rm -rf -- "${P:?}"; ${AS:-} simaur fetch --json "$@" $P > /tmp/fetched; i=$(python3 -Ic 'import json; print(json.load(open("/tmp/fetched"))["id"])'); }
f z-3 z-side f-ok; is "what each of them lacks" "$(python3 -Ic 'import json; print({a["base"]: [l for l in a["lacks"] if l != "fakeroot"] for a in json.load(open("/tmp/fetched"))["aur"]} == {"z-1": ["o-lib"], "z-2": [], "z-3": ["tree"], "z-side": [], "f-ok": []})')" True
aur <<'P'
add('f-ok', p('f-ok', ver='2'), status='safe')
P
j "one of them" 0 'has == "f-ok" and j["packages"][0]["version"] == "1-1"' $B --from $P --id $i --only f-ok $D; is "nothing else is said" "$(grep -v "^==> \|^  -> \|^$" /tmp/err)" ""
j "without another one" 17 'e == ("waits", "o-lib", "tree") and j["lacks"] == ["o-lib", "tree"]' $B --from $P --skip z-side $D; pacman -S --noconfirm o-lib tree > /dev/null 2>&1
for b in z-1 z-2 z-3 z-side; do while ${AS:-} $B --json --from $P --id $i --only $b $D > /tmp/json 2> /tmp/err; [ $? = 17 ]; do yes | pacman -U $(jq_ '" ".join(p["file"] for p in j["packages"])' < /tmp/json) > /dev/null 2>&1; done; done; is "one after the other" "$(jq_ 'has' < /tmp/json)" "$([ -n "$WITH" ] && echo "f-ok z-2 z-3 z-side" || echo "f-ok z-3 z-side")"
t "one that isn't in it" 4 $B --from $P --only z-other $D; t "another plan" 12 $B --from $P --id "$(printf '0%.0s' $(seq 64))" $D; echo x >> $P/f-ok/PKGBUILD; t "somebody has changed it" 12 $B --from $P $D; drop z-1; drop z-2; drop o-lib tree; clean
echo "--- from the last commit"
[ -n "$WITH" ] || { # Shut in, nobody gets to a project that's as near as this one.
HAS=f-proj-git it "a first one" 0 f-proj-git $D; j "that's the newest" 0 'has == "" and j["current"] == ["f-proj-git"]' $B f-proj-git $D; more "commit(R + '/codework/proj', {'a': '2'}, R + '/code/proj.git')"; clean; HAS=f-proj-git it "a new one" 0 f-proj-git $D; is "it's that one" "$(pacman -Q f-proj-git | cut -d. -f1)" "f-proj-git r2"
it "whether it's new or not" 0 --rebuild f-proj-git $D; clean; it "built again" 0 --rebuild f-proj-git $D; is "and installed" "$(grep -c "reinstalling" /tmp/all)" 1; drop f-proj-git; clean; }
echo "--- who provides it"
own o-one 1-1 0 '' 'provides = o-thing' 'conflict = o-thing'; own o-other 1-1 0 '' 'provides = o-thing' 'conflict = o-thing'; aur <<'P'
add('z-thing', p('z-thing', more='depends=(o-thing)'))
P
IS=o-thing j "pacman may ask" 17 '" ".join(j["lacks"])' $B z-thing $D; IS=o-other j "but not if that's said" 17 '" ".join(j["lacks"])' $B --prefer o-other z-thing $D; HAS="z-thing o-other" NOT=o-one it "that one's taken" 0 --prefer o-other z-thing $D; drop z-thing; drop o-other; clean
HAS="f-prov-a f-wants-thing" NOT=f-prov-b it "of the AUR's as well" 0 --prefer f-prov-a f-wants-thing $D; drop f-wants-thing; drop f-prov-a; clean
echo "--- what goes for it"
own f-old 1-1 0; pacman -S --noconfirm f-old > /dev/null 2>&1; j "it says so" 0 'j["remove"] == [{"name": "f-old", "version": "1-1", "by": "f-conf", "automatic": False}]' $B f-conf $D; HAS=f-old t "and is still there" 0 $B f-conf $D; drop f-old; clean
echo "--- cut off"
(${AS:-} setsid simaur build --json f-ok f-slow $D > /tmp/json 2> /tmp/err; echo $? > /tmp/code) & for i in $(seq 600); do grep -q "building now" /tmp/err && break; sleep .1; done; is "one at a time" "$(${AS:-} $B f-new $D 2>&1 | grep -c "another simaur is using")" 1; p=$(pgrep -x simaur | head -1); kill -INT "$p"; wait $!; is "it ends" "$(cat /tmp/code)" 130; is "with what's done" "$(jq_ '(has, e)' < /tmp/json)" "('f-ok', ('stopped',))"; is "nothing's left" "$(state)" ""; NEVER="building f-ok" t "which isn't built again" 0 $B f-ok $D; clean
over
