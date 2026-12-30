# Which of two that have the same name, and what building takes without saying so.
. /t/lib.sh; apart; start "$WITH"; I="simaur install --yes"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
bare() { echo "\"pkgname=$1\npkgver=1\npkgrel=1\narch=(any)\nlicense=(MIT)\n$2\npackage() { install -Dm644 /dev/null \\\"\$pkgdir/usr/share/$1\\\"; }\n\""; }
own o-both 1-1 0
aur <<P
add('o-both', p('o-both', ver='3')); add('z-needs', p('z-needs', more='depends=(o-both)')); add('z-plain', $(bare z-plain)); add('z-over', $(bare z-over 'depends=(z-made)')); add('z-made', p('z-made'))
P
of() { pacman -Q o-both 2>/dev/null; pacman -Qqe o-both 2>/dev/null; }
echo "--- by which name"
HAS=o-both NEVER="building" t "the repository's comes first" 0 $I o-both; is "it's that one" "$(of | xargs)" "o-both 1-1 o-both"; drop o-both
SAYS="o-both.*3-1" t "the plan has the AUR's" 0 simaur plan aur/o-both; HAS=o-both SAYS="building" t "the AUR's if that's asked for" 0 $I aur/o-both; is "that one now" "$(of | xargs)" "o-both 3-1 o-both"
NEVER="building" t "once more there's nothing to do" 0 $I aur/o-both; HAS="o-both z-needs" t "it does for others" 0 $I z-needs; is "and stays" "$(of | xargs)" "o-both 3-1 o-both"; drop z-needs; drop o-both
rm -rf /tmp/plan; t "fetch" 0 simaur fetch aur/o-both /tmp/plan; is "a plain name in there" "$(python3 -Ic 'import json; print(json.load(open("/tmp/plan/plan.json"))["names"])')" "['o-both']"; HAS=o-both SAYS="building" t "from the folder it's the same" 0 $I --from /tmp/plan; is "still the AUR's" "$(of | xargs)" "o-both 3-1 o-both"; drop o-both
SAYS="nobody-has-it" NOT=tree t "one that only a repository has" 4 $I aur/tree aur/nobody-has-it; t "and one that isn't a name" 4 $I aur/../x; t "nor is this" 4 $I aur/; t "nor that" 4 $I aur/aur/z-plain
HAS="tree z-plain" t "both kinds at once" 0 $I tree aur/z-plain; drop tree z-plain
echo "--- what nobody names"
tools() { simaur plan --json "$@" | python3 -Ic 'import json, sys; print(*sorted(p["name"] for p in json.load(sys.stdin)["repository"] if p["name"] in ("base-devel", "fakeroot", "binutils")))'; }
pacman -Rdd --noconfirm base-devel fakeroot > /dev/null 2>&1
is "just packing" "$(tools z-plain)" fakeroot; is "something is compiled" "$(tools z-made)" "base-devel fakeroot"; is "or just what it needs" "$(tools z-over)" "base-devel fakeroot"
HAS=z-plain NOT="base-devel fakeroot" t "it's packed, and that goes again" 0 $I z-plain; HAS="z-over z-made" NOT="base-devel fakeroot" t "and so does all of it" 0 $I z-over
over
