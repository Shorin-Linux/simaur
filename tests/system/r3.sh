# What ends with which number, and what's noticed before anything is built. WITH=bubblewrap or not.
. /t/lib.sh; start "$WITH"; A="python3 -I /t/at.py -t 60"; I="simaur install --yes"
[ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
echo "--- lock"
rm -f /var/cache/pacman/pkg/f-*
touch /var/lib/pacman/db.lck; b=$EPOCHSECONDS; NEVER="uilding" SAYS="database is locked"
out=$(${AS:-} $I f-new figlet 2>&1 < /dev/null); c=$?; e=$((EPOCHSECONDS - b)); [ -e /var/lib/pacman/db.lck ] || echo "WRONG the lock is gone"; rm -f /var/lib/pacman/db.lck; NOT="f-new figlet" check "left behind, seen before building" 10 $c "$out"; echo "after $e s"
NEVER= SAYS=
mkdir -p /var/cache/simaur; echo "f-nothing 1" > /var/cache/simaur/tools; touch /var/lib/pacman/db.lck; b=$EPOCHSECONDS; out=$(${AS:-} $I f-new 2>&1 < /dev/null); c=$?; rm -f /var/lib/pacman/db.lck /var/cache/simaur/tools; NOT=f-new check "with something to clean up" 10 $c "$out"; echo "after $((EPOCHSECONDS - b)) s"
touch /var/lib/pacman/db.lck; (exec 9> /var/lib/pacman/db.lck; sleep 15; rm -f /var/lib/pacman/db.lck) & HAS=f-new SAYS="another program is using pacman" t "somebody else has it" 0 $I f-new; drop f-new
if [ -n "${USER_:-}" ]; then echo "--- password"
useradd -m w 2>/dev/null; echo w:right | chpasswd; echo "w ALL=(ALL) ALL" > /etc/sudoers.d/wheel-w; chmod 600 /etc/sudoers.d/wheel-w; cp /etc/passwd /tmp/passwd
W="setpriv --reuid w --regid w --init-groups env HOME=/home/w USER=w"; pw() { (cd /home/w; $W $A "$@"); }
NOT=f-new SAYS="code 130" NEVER="root priv" AS= t "^C at the password" 0 pw "password for=^C" -- $I f-new
NOT=f-new SAYS="code 143|code 130" AS= t "SIGTERM at the password" 0 pw "password for=@TERM" -- $I f-new; sleep 1; ps -eo pid,args | grep "[s]udo" && echo "WRONG sudo is left"
NOT=f-new SAYS="code 9" AS= t "a wrong one three times" 0 pw "password for=x" "ry again=y" "ry again=z" -- $I f-new
faillock --user w --reset; HAS=f-new SAYS="code 0" AS= t "the right one" 0 pw "password for=right" -- $I f-new; drop f-new; fi
echo "--- files that aren't valid"
echo 'commit(R + "/work/f-new", {".SRCINFO": "pkgbase = \n"}, R + "/git/f-new.git")' > /tmp/bad.py; python3 -I /t/aur.py setup /tmp/bad.py; NOT=f-new SAYS="build files of f-new are invalid" t "a .SRCINFO that can't be read" 15 $I f-new
python3 -I /t/aur.py setup /t/recipes.py; rm -f /tmp/evil-ran
echo "--- offline"
$I f-new f-dep f-split > /dev/null 2>&1; pacman -S --noconfirm --asdeps tree > /dev/null 2>&1
touch /tmp/net-off; SAYS="weren't checked for newer versions: f-new f-dep" t "all is there, and no network" 0 $I f-new f-dep tree; pacman -Qe tree > /dev/null || echo "WRONG tree isn't marked"
SAYS="f-lib" t "a dependency by its name" 0 $I f-lib; NOT=f-ok t "one is missing" 7 $I f-new f-ok; HAS=figlet t "from a repository, as it's in the cache" 0 $I f-new figlet; t "updates" 7 simaur updates; simaur plan --json f-new 2>&1 | cut -c1-600; rm /tmp/net-off
echo 503 > /tmp/aur-bad; SAYS="weren't checked" t "all is there, and the AUR is out of order" 0 $I f-new f-dep; rm /tmp/aur-bad; drop f-new f-dep f-split f-lib figlet tree
echo "--- a sandbox that wasn't planned"
mv /usr/bin/bwrap /usr/bin/bwrap.off 2>/dev/null; rm -rf /tmp/p; ${AS:-} simaur fetch f-new /tmp/p > /dev/null 2>&1; mv /usr/bin/bwrap.off /usr/bin/bwrap 2>/dev/null
SAYS="planned without a sandbox|no sandbox" NOT=f-new t "wants one, planned without" 14 $I --sandbox --from /tmp/p; HAS=f-new t "as it was planned" 0 $I --from /tmp/p; drop f-new; rm -rf /tmp/p
if [ -n "$WITH" ]; then ${AS:-} simaur fetch f-dep /tmp/p > /dev/null 2>&1; HAS=f-new t "with one" 0 bash -c "simaur fetch f-new /tmp/q > /dev/null && $I --sandbox --from /tmp/q"; drop f-new; mv /usr/bin/bwrap /usr/bin/bwrap.off; NOT="f-dep tree" SAYS="no sandbox" t "planned with one, which is gone" 14 $I --from /tmp/p; mv /usr/bin/bwrap.off /usr/bin/bwrap; fi
over
