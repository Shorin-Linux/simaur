# Whether what's shown is what's done: leaving some out of a plan, those that can't be, and an AUR that's out of order.
. /t/lib.sh; start "$WITH"; I="simaur install --yes"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
R="exec(open('/t/recipes.py').read().split('\n')[1])"; aur() { { echo "$R"; cat; } > /tmp/s.py; python3 -I /t/aur.py setup /tmp/s.py; }
mkdir -p /srv/own; own() { python3 -I /t/repo.py make /srv/own "$@"; }; own o-first 1-1 0; setsid python3 -I /t/repo.py serve /srv/own 8089 > /dev/null 2>&1 &
sleep .5; P=/tmp/plan; id() { python3 -I -c 'import json; print(json.load(open("/tmp/plan/plan.json"))["id"])'; }; there() { pacman -Q "$@" 2>/dev/null | xargs; }
is() { n=$((n + 1)); if [ "$2" = "$3" ]; then echo "ok    $1"; else bad=$((bad + 1)); echo "WRONG $1: $2 for $3"; fi; }
echo "--- some of a plan"
aur <<'P'
add('z-cron', p('z-cron', more='depends=(o-cron)')); add('z-other', p('z-other')); add('z-own', p('z-own', more='depends=(o-dep)')); add('z-tool', p('z-tool', more='makedepends=(o-dep o-more)'))
add('z-two', "pkgbase=z-two\npkgname=(z-two z-two-doc)\npkgver=1\npkgrel=1\narch=(any)\nlicense=(MIT)\npackage_z-two() { install -Dm644 /dev/null \"$pkgdir/usr/share/z-two\"; }\npackage_z-two-doc() { install -Dm644 /dev/null \"$pkgdir/usr/share/z-two-doc\"; }\n")
P
own o-one 1-1 0 '' 'provides = o-cron' 'conflict = o-cron'; own o-other 1-1 0 '' 'provides = o-cron' 'conflict = o-cron'
rm -rf $P; SAYS="other packages that provide it: o-one" t "fetch, with a choice" 0 simaur fetch --prefer o-other z-cron z-other $P; HAS="o-other z-cron" NOT="o-one z-other" NEVER="o-one" t "the choice is still that one" 0 $I --from $P --id "$(id)" --skip z-other; drop z-cron o-other
rm -rf $P; own o-more 1-1 0; own o-dep 1-1 0; t "fetch" 0 simaur fetch z-own z-tool z-other $P; i=$(id)
HAS="z-own o-dep" NOT="z-other z-tool o-more" t "less of the repositories as well" 0 $I --from $P --id $i --skip z-other --skip z-tool; drop z-own
own o-extra 1-1 0 'post_install() { touch /evil; }'; own o-dep 2-1 0 '' 'depend = o-extra'
NOT="z-own o-dep o-extra" t "the repositories have moved on" 12 $I --from $P --id $i; NOT="z-own o-dep o-extra" t "the same with some left out" 12 $I --from $P --id $i --skip z-other
HAS="z-other" NOT="o-dep" t "what has changed isn't needed any more" 0 $I --from $P --id $i --skip z-own --skip z-tool; drop z-other
# One of a recipe's packages is there and stays as it is.
$I z-two-doc > /dev/null 2>&1; b=$(pacman -Qi z-two-doc | grep "Install Date"); sleep 1; rm -rf $P; t "fetch the other half" 0 simaur fetch z-two-doc z-two z-other $P; HAS="z-two" t "the first half stays" 0 $I --from $P --skip z-other; is "it's the same" "$(pacman -Qi z-two-doc | grep "Install Date")" "$b"; drop z-two z-two-doc
echo "--- what goes for another one"
own o-was 1-1 0 '' 'provides = o-thing'; own o-is 1-1 0 '' 'conflict = o-was'; pacman -S --noconfirm o-was > /dev/null 2>&1
aur <<'P'
add('z-thing', p('z-thing', more='depends=(o-thing)')); add('z-made', p('z-made', more='makedepends=(o-thing)'))
P
NOT="o-is z-thing" HAS=o-was SAYS="o-thing" t "somebody needs what would go" 6 $I o-is z-thing; NOT="o-is z-made" HAS=o-was SAYS="conflict" t "somebody is built with it" 6 $I o-is z-made; drop o-was
over
