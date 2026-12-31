# What would never come to an end: groups, which are never there however often they're installed.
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
over
