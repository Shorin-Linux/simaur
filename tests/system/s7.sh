# What would never come to an end: groups, which are never there however often they're installed, and servers that take a connection and say nothing. The projects are near, so nothing is shut in.
. /t/lib.sh; apart; start ""; I="simaur install --yes"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
echo "--- a group"
own o-member 1-1 0 '' 'group = o-grp' 'group = o-both'; pacman -Sg o-grp
aur <<'P'
add('f-grp', p('f-grp', more='depends=(o-grp)')); add('f-grp-tool', p('f-grp-tool', more='makedepends=(o-grp f-lib)')); add('f-grp-far', p('f-grp-far', more='depends=(f-grp-tool)'))
add('o-both', p('o-both')); add('f-both', p('f-both', more='depends=(o-both f-lib)'))
P
for c in "install --yes" "plan" "build"; do d=; [ "$c" != build ] || d=/tmp/none; for x in f-grp f-grp-tool f-grp-far; do NOT="o-member $x f-lib" SAYS=o-grp t "$c $x" 6 simaur $c $x $d; done; done
HAS=f-ok NOT="f-grp o-member" SAYS=o-grp t "the rest goes on" 6 $I --keep-going f-grp f-ok; drop f-ok
HAS="f-both o-both f-lib" NOT=o-member t "the AUR has one that's called like that" 0 $I f-both; drop f-both; drop o-both f-lib
HAS=o-member t "it can still be asked for" 0 $I o-grp; NOT=f-grp t "and it isn't there for others then either" 6 $I f-grp; drop o-member
echo "--- nobody answers"
aur <<'P'
for n in range(9): add(f'f-hang{n}-git', p(f'f-hang{n}-git', more=f"source=('git+https://code.example.org/hang/{n}a.git' 'git+https://code.example.org/hang/{n}b.git')\nsha256sums=(SKIP SKIP)"))
add('f-far', p('f-far', ver='2'), status='safe')
P
fake() { local d=/var/lib/pacman/local/$1-$2; mkdir -p $d; printf "%%%s%%\n%s\n\n" NAME $1 VERSION $2 BASE ${3:-$1} DESC x ARCH any BUILDDATE 1700000000 INSTALLDATE 1700000000 PACKAGER x SIZE 1 VALIDATION none > $d/desc; printf '%%FILES%%\n' > $d/files; }
took() { local s=$(date +%s); ${AS:-} simaur updates --json > /tmp/u.json 2> /tmp/u.err; c=$?; s=$(($(date +%s) - s)); [ $s -ge $1 ] && [ $s -le $2 ] && echo "$c in time" || echo "$c after $s s"; }
of() { python3 -Ic 'import json, sys; j = json.load(open("/tmp/u.json")); print(eval(sys.argv[1]))' "$1"; }
hang=$(echo f-hang{0..8}-git); for x in $hang; do fake $x 1.r1.gabcdef0-1; done; fake f-proj-git 1.r1.gabcdef0-1 f-hang0-git; fake f-far 1-1; fake f-nowhere 1-1
is "projects: each has its time, and all of them together" "$(took 9 22)" "0 in time"
is "what's known counts, and the rest is named" "$(of '[u["name"] for u in j["updates"]], " ".join(j["unchecked"]), j["missing"], j["aur_error"]')" "(['f-far', 'f-proj-git'], '$hang', ['f-nowhere'], None)"
sleep .5; is "nobody goes on waiting" "$(ps -eo args | grep -c '[g]it.*remote-https')" 0
touch /tmp/aur-hangs; is "the AUR" "$(took 9 22)" "0 in time"
is "that's said, and VAUR's count" "$(of '[u["name"] for u in j["updates"]], len(j["unchecked"]), j["missing"], j["aur_error"]')" "(['f-far'], 11, [], {'kind': 'offline', 'names': []})"
SAYS="couldn't connect to aur.archlinux.org" t "and in words" 0 simaur updates; rm /tmp/aur-hangs
over
