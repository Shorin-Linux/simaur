# What's installed only goes if somebody said so.
. /t/lib.sh; apart; start "$WITH"; I="simaur install --yes"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
R="exec(open('/t/recipes.py').read().split('\n')[1])"; aur() { { echo "$R"; cat; } > /tmp/s.py; python3 -I /t/aur.py setup /tmp/s.py; }
mkdir -p /srv/own; own() { python3 -I /t/repo.py make /srv/own "$@"; }; own o-first 1-1 0; setsid python3 -I /t/repo.py serve /srv/own 8089 > /dev/null 2>&1 &
sleep .5; P=/tmp/plan; there() { pacman -Q "$@" 2>/dev/null | xargs; }
is() { n=$((n + 1)); if [ "$2" = "$3" ]; then echo "ok    $1"; else bad=$((bad + 1)); echo "WRONG $1: $2 for $3"; fi; }
split() { echo "\"pkgbase=z-split\npkgname=($2)\npkgver=$1\npkgrel=1\narch=(any)\nlicense=(MIT)\n$(for i in $2; do printf '%s' "package_$i() { $([ "$i:$1" != z-split:2 ] || echo "conflicts=(z-split-old);") install -Dm644 /dev/null \\\"\$pkgdir/usr/share/$i\\\"; }\\n"; done)\""; }
aur <<P
for n in ('z-was', 'z-a', 'z-b', 'z-c', 'z-d'): add(n, p(n))
add('z-new', p('z-new', more='conflicts=(z-was)')); add('z-split', $(split 1 "z-split z-split-old"))
P
own o-was 1-1 0; own o-new 1-1 0 '' 'conflict = o-was'; own o-name 1-1 0; own o-named 1-1 0 '' 'conflict = o-name' 'replaces = o-name'
$I z-was z-a z-b z-c z-d z-split z-split-old o-was o-name > /dev/null 2>&1; is "they're there" "$(there z-was z-a z-b z-c z-d z-split z-split-old o-was o-name | wc -w)" 18
echo "--- install"
HAS=z-was NOT=z-new NEVER="building" SAYS="installing z-new would remove z-was.*--replace" t "one of the AUR's" 16 $I z-new; HAS=o-was NOT="o-new" SAYS="would remove o-was" t "one of a repository's" 16 $I o-new
SAYS="Removed: z-was-1-1 .in conflict with z-new" t "the plan names it" 0 simaur plan z-new; HAS="z-was o-first" NOT=z-new SAYS="left out z-new: installing z-new would remove" t "with --keep-going the rest is installed" 16 $I -k z-new o-first
HAS="z-new o-new" NOT="z-was o-was" t "if it was allowed" 0 $I --replace z-new o-new; pacman -Rns --noconfirm z-new o-new > /dev/null 2>&1; $I z-was o-was > /dev/null 2>&1
echo "--- a plan that was looked at"
rm -rf $P; t "fetch" 0 simaur fetch z-new $P; HAS=z-was NOT=z-new NEVER="building" SAYS="would remove z-was" t "--yes doesn't agree to that" 16 $I --from $P; HAS=z-new NOT=z-was t "together with --replace it does" 0 $I --replace --from $P
pacman -Rns --noconfirm z-new > /dev/null 2>&1; $I z-was > /dev/null 2>&1; HAS=z-new NOT=z-was SAYS="Removed: z-was" t "somebody agreed at the terminal" 0 python3 -I /t/at.py -t 60 "[Y/n]=y" -- simaur install z-new; pacman -Rns --noconfirm z-new > /dev/null 2>&1; $I z-was > /dev/null 2>&1
echo "--- update"
aur <<P
add('z-a', p('z-a', ver='2', more='conflicts=(z-was)')); add('z-b', p('z-b', ver='2')); add('z-c', p('z-c', ver='2', more='depends=(o-named)')); add('z-d', p('z-d', ver='2', more='depends=(o-new)')); add('z-split', $(split 2 "z-split"))
P
SAYS="left out z-d: installing o-new would remove o-was" t "those that would remove something are left out" 16 simaur update --yes; is "the others are new, and took what's theirs" "$(there z-was z-a z-b z-c z-d z-split z-split-old o-was o-name o-named)" "z-was 1-1 z-a 1-1 z-b 2-1 z-c 2-1 z-d 1-1 z-split 2-1 o-was 1-1 o-named 1-1"
HAS="z-was o-was" SAYS="left out z-a: installing z-a would remove z-was" NEVER="building" t "nothing is built for them" 16 simaur update --yes; HAS="z-a z-d o-new" NOT="z-was o-was" t "if it's allowed they go on" 0 simaur update --yes --replace; SAYS="up to date" t "that's it" 0 simaur update --yes
over
