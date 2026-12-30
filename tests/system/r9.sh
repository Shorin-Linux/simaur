# As an interface in bash would use it, a review in between. WITH=bubblewrap or not, USER_ in the VM.
. /t/lib.sh; start "jq $WITH"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"; P="bash /t/pac.sh"; export PICK SKIP ONLY MORE
why() { pacman -Qi "$1" 2>/dev/null | sed -n 's/^Install Reason *: //p' | grep -q "$2" || { bad=$((bad + 1)); echo "WRONG $1 isn't $2"; }; }
mk() { cat > /tmp/v.py <<P
exec(open('/t/recipes.py').read().split('\n')[1])
add('q-app', p('q-app', ver='$1', more='depends=(q-lib q-any)\nmakedepends=(q-tool tree)')); add('q-lib', p('q-lib', ver='$1')); add('q-tool', p('q-tool', ver='$1', more='depends=(q-lib)'))
add('q-one', p('q-one', more='provides=(q-any)'), votes=9); add('q-two', p('q-two', more='provides=(q-any)'), votes=3)
add('q-alone', p('q-alone', ver='$1')); add('q-bad', p('q-bad', more='depends=(no-such-thing)')); add('q-more', p('q-more', ver='$1', more='depends=(q-alone)'))
P
python3 -I /t/aur.py setup /tmp/v.py; }
mk 1; pacman -Rns --noconfirm tree > /dev/null 2>&1; cp /etc/passwd /tmp/passwd
SHOW=1 SAYS="left out q-bad: needs no-such-thing q-bad" HAS="q-app q-lib q-two q-more q-alone" NOT="q-tool tree q-one q-bad" PICK=q-two t "install, with a choice" 0 $P install q-app q-more q-bad > /tmp/o; grep -v "^==\|^  ->" /tmp/o; why q-two "Installed as"; why q-app Explicit; why q-alone "Installed as"
SAYS="^installed|installed: q-alone" HAS=q-alone t "once more" 0 $P install q-alone; why q-alone Explicit
mk 2; SHOW=1 ONLY="q-more q-alone" SAYS="changes since 1-1: [1-9]" t "some updates" 0 $P update > /tmp/o; grep "^update\|^review\|^\[\|^ok\|^WRONG" /tmp/o; why q-more Explicit; pacman -Q q-more q-app q-alone
SHOW=1 SKIP=q-lib SAYS="also left out" t "turned down, and another one needs it" 0 $P update > /tmp/o; tail -5 /tmp/o; grep "^WRONG" /tmp/o; pacman -Q q-app q-lib
SAYS="nothing to install" SKIP="q-app q-lib" t "all turned down" 0 $P update; SAYS="installed: .*q-app" t "all the rest" 0 $P update; why q-lib "Installed as"; pacman -Q q-app q-lib q-two; SAYS="" t "nothing more" 0 $P update
MORE="--skip nothing" SAYS="nothing" t "skips what isn't there" 4 $P install q-alone
drop q-app; drop q-more; drop q-alone; PICK=q-two SKIP=q-two SAYS="nothing to install" t "turned down what's chosen" 0 $P install q-app; pacman -Qq | grep "^q-"
SKIP=q-more HAS=q-alone NOT=q-more t "without what only that needs" 0 $P install q-more q-alone; why q-alone Explicit
over
