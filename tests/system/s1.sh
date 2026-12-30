# Whether what's shown is what's done: leaving some out of a plan, those that can't be, and an AUR that's out of order.
. /t/lib.sh; apart; start "$WITH"; I="simaur install --yes"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
own o-first 1-1 0
P=/tmp/plan; id() { python3 -I -c 'import json; print(json.load(open("/tmp/plan/plan.json"))["id"])'; }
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
aur <<'P'
add('z-first', p('z-first')); add('z-next', p('z-next', more='makedepends=(z-first)\nconflicts=(z-first)'))
P
$I z-first > /dev/null 2>&1; HAS=z-next NOT=z-first t "it's built with what it takes the place of" 0 $I --replace z-next; drop z-next
echo "--- those that can't be"
own o-ga 1-1 0 '' 'group = o-grp'; own o-gb 1-1 0 '' 'group = o-grp' 'conflict = o-ga'; own o-bad 1-1 0 '' 'depend = nobody-has-this'; own o-x 1-1 0 '' 'conflict = o-y'; own o-y 1-1 0
aur <<'P'
for n in ('z-other', 'z-good', 'z-tree', 'z-bad', 'z-x', 'z-y', 'z-last'): add(n, p(n))
P
t "a group in conflict with itself" 6 simaur plan o-grp; HAS=z-other SAYS="left out o-grp: o-ga and o-gb are in conflict" t "the same, and one more" 6 timeout 60 $I -k o-grp z-other; drop z-other
HAS=z-other NOT=o-bad SAYS="left out o-bad: dependency nobody-has-this of o-bad" t "one of a repository's lacks something" 6 $I -k z-other o-bad; NOT="z-last o-bad" t "without --keep-going it's nothing" 6 $I z-last o-bad
$I z-good z-tree z-bad z-x z-y z-last tree > /dev/null 2>&1; own tree 99-1 0
aur <<'P'
for n, d in (('z-good', ''), ('z-tree', 'tree>=99'), ('z-bad', 'o-bad'), ('z-x', 'o-x'), ('z-y', 'o-y'), ('z-last', '')): add(n, p(n, ver='2', more=f"depends=('{d}')" if d else ''))
P
SAYS="left out z-tree: the system has to be updated first" t "updates, some of which can't be" 6 simaur update --yes; is "all the others are new" "$(there z-bad z-good z-last z-tree z-x z-y)" "z-bad 1-1 z-good 2-1 z-last 2-1 z-tree 1-1 z-x 2-1 z-y 1-1"
drop z-good z-tree z-bad z-x z-y z-last tree o-x z-other
echo "--- more than one plan can have"
aur <<'P'
for n in ('m-000', 'm-150', 'm-204'): add(n, p(n, ver='2', more="depends=('m-204>=2')" if n == 'm-000' else ''))
import os
for i in range(205):
    n = f'm-{i:03}'; info.setdefault(n, {'Name': n, 'PackageBase': n, 'Version': '2-1', 'NumVotes': 1, 'Provides': []})
    d = f'/var/lib/pacman/local/{n}-1-1'; os.makedirs(d); open(d + '/desc', 'w').write(''.join(f'%{k}%\n{v}\n\n' for k, v in (('NAME', n), ('VERSION', '1-1'), ('BASE', n), ('DESC', 'x'), ('ARCH', 'any'), ('BUILDDATE', 1), ('INSTALLDATE', 1), ('PACKAGER', 'x'), ('SIZE', 1), ('VALIDATION', 'none')))); open(d + '/files', 'w').write('%FILES%\n\n')
P
SAYS="at most 200 AUR packages" t "asked for" 1 simaur plan --rebuild $(seq -f 'm-%03.0f' 0 204)
b=$EPOCHSECONDS; simaur update --yes > /tmp/many 2>&1; c=$?; echo "after $((EPOCHSECONDS - b)) s"; is "they end with why the first one isn't there" $c 4; is "from the first to the last" "$(pacman -Q | grep "^m-.* 2-1" | xargs)" "m-000 2-1 m-150 2-1 m-204 2-1"; is "each is only built once" "$(grep -c "building m-" /tmp/many)" 3; is "each of the rest is named" "$(grep -c "left out m-" /tmp/many)" 202
rm -rf /var/lib/pacman/local/m-*
echo "--- the AUR is out of order"
own o-prov 1-1 0 '' 'provides = z-name'; own o-real 1-1 0; aur <<'P'
add('z-name', p('z-name'))
P
SAYS="1. z-name 1-1" t "there's one in the AUR" 0 simaur plan z-name; echo 503 > /tmp/aur-bad
NOT="o-prov z-name o-real" t "nothing else is taken for it" 7 $I z-name o-real; HAS=o-real NOT=o-prov SAYS="left out z-name: aur.archlinux.org" t "with --keep-going the rest is installed" 7 $I -k z-name o-real; HAS=o-real t "one of just that name in a repository" 0 $I o-real
pacman -S --noconfirm o-prov > /dev/null 2>&1; SAYS="1 installed package couldn't be checked for newer versions: z-name" t "something that's there stands for it" 0 $I z-name; rm /tmp/aur-bad; drop o-prov o-real
echo "--- it moves on while it's installed"
own o-dep 3-1 0; own o-extra 1-1 0; aur <<'P'
add('z-own', p('z-own', more='depends=(o-dep)'))
P
mv /usr/bin/pacman /usr/bin/pacman.is; printf '#!/bin/bash\n/usr/bin/pacman.is "$@"; c=$?; [ "$1" != -Sw ] || SIMAUR_BOX=1 PATH=/usr/bin python3 -I /t/repo.py make /srv/own o-dep 4-1 0 "" "depend = o-extra"; exit $c\n' > /usr/bin/pacman; chmod +x /usr/bin/pacman
NOT="o-dep o-extra z-own" SAYS="differs from the plan" t "after pacman was asked what it would do" 12 $I z-own; mv /usr/bin/pacman.is /usr/bin/pacman; HAS="o-dep o-extra z-own" t "and the next time" 0 $I z-own; drop z-own
aur <<'P'
add('z-ahead', p('z-ahead'))
P
HAS=z-ahead t "one of the AUR's" 0 $I z-ahead; aur <<< "info['z-ahead']['Version'] = '2-1'"
NEVER="building" SAYS="up to date: z-ahead" t "the AUR says there's a newer one, but doesn't have it" 0 $I z-ahead; NEVER="building" t "nor for an update" 0 simaur update --yes; SAYS="building" t "unless it's wanted" 0 $I --rebuild z-ahead; drop z-ahead
over
