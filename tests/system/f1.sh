. /t/lib.sh; start "$WITH"
[ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
I="simaur install --yes"
HAS=f-ok t "one" 0 $I f-ok; SAYS="up to date" t "again" 0 $I f-ok; t "again without --yes" 0 simaur install f-ok
HAS="f-dep f-lib" NOT="f-tool tree" t "with dependencies from both" 0 $I f-dep
HAS="f-split f-split-doc" t "split, one asked for" 0 $I f-split
NOT="f-nope f-new" SAYS="f-nope" t "one doesn't exist, none is installed" 4 $I f-nope f-new
SAYS="f-gone" NOT=f-gone t "deleted from the server" 4 $I f-gone
SAYS="f-renamed" t "called otherwise by now" 4 $I f-renamed
NOT=f-fail HAS=f-new SAYS="failed to build f-fail" t "one fails, others go on" 8 $I f-fail f-new
NOT="f-needs-fail f-fail" SAYS="didn't build f-needs-fail" t "needs one that fails" 8 $I f-needs-fail
pacman -Q f-old > /dev/null 2>&1; HAS=f-old t "old" 0 $I f-old; HAS=f-conf SAYS="Removed: f-old" t "in conflict with an installed one" 0 $I --replace f-conf
SAYS="conflict" t "two asked for in conflict" 6 $I f-against f-old f-conf
SAYS="f-dep" HAS=f-lib NOT=f-breaks t "would break another" 6 $I f-breaks
SAYS="exist in the system" NOT=f-files t "files of somebody else" 6 $I f-files
HAS="f-cyc-a f-cyc-b" t "a circle" 0 $I f-cyc-a; drop f-cyc-a f-cyc-b; SAYS=architecture t "other processor" 6 $I f-arch; SAYS="no-such-thing-xyz" t "nobody has what it needs" 6 $I f-nodep
HAS=f-other t "other version than it says" 0 $I f-other; t "again" 0 $I f-other
SAYS=cowsay NOT="f-more cowsay" t "needs something it hadn't said" 6 $I f-more
HAS="f+plus@1.2_x" t "odd name" 0 $I "f+plus@1.2_x"
SAYS="danger 9/10" NOT=f-danger t "unsafe" 5 $I f-danger; NOT="f-danger f-on-danger" t "on something unsafe" 5 $I f-on-danger; HAS="f-danger f-on-danger" t "unsafe, but named" 0 $I --unsafe f-danger f-on-danger
SAYS="f-stale 1-1" t "VAUR's older state" 0 simaur plan f-stale
SAYS="hook ran" HAS=f-hook t "install script" 0 $I f-hook
NEVER="^root$" HAS="f-user f-user2" t "who builds" 0 $I f-user2 f-user; echo "$(grep -c f-daemon /etc/passwd) user of its own"; cp /etc/passwd /tmp/passwd
HAS=f-prov-b NOT=f-prov-a t "most votes of those that provide it" 0 $I f-wants-thing
for i in 1 2 3; do NOT=f-evil$i t "hostile $i" 6 $I f-evil$i; done; t "hostile 4" 15 $I f-evil4; t "hostile 5" 15 $I f-evil5; t "nothing runs before" 0 simaur plan f-evil6; t "hostile 7" 4 $I f-evil7; t "hostile version" 4 $I f-v
t "hostile names" 4 $I -- "../x" "-x" "a b" "f-ok/../.."  2>&1; t "no package" 4 $I -- --root=/x; t "nothing" 2 simaur install; t "empty name" 4 $I ""
! command -v bwrap > /dev/null || { over; exit; } # A sandbox leads to no server on this computer.
HAS=f-proj-git t "-git" 0 $I f-proj-git; SAYS="up to date" t "same commit" 0 $I f-proj-git; SAYS="up to date" t "no updates" 0 simaur updates
python3 -I - <<'P'
import sys; sys.argv = ['', 'none']
src = open('/t/aur.py').read().split("if sys.argv[1]")[0]; exec(src); commit(R + '/codework/proj', {'a': '2'}, R + '/code/proj.git')
P
SAYS="f-proj-git .*latest commit" t "a new commit" 0 simaur updates; HAS=f-proj-git SAYS="installed: f-proj-git" t "update" 0 simaur update --yes; SAYS="up to date" t "updated" 0 simaur update --yes
SAYS="f-proj-git r2" t "by its version" 0 pacman -Q f-proj-git
over
