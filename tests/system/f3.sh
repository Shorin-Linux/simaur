# Disks, locks, two at once, lists that are old, and what other programs do with it.
. /t/lib.sh; start "$WITH"; I="simaur install --yes"
[ -z "${USER_:-}" ] || { AS="bash /t/as_u.sh"; C=/home/u/.cache/simaur; }
C=${C:-/var/cache/simaur}
quiet() { for i in $(seq 40); do [ -n "$(state)" ] || break; sleep .5; done; }
echo "--- disk"
mkdir -p $C; [ -z "${USER_:-}" ] || chown -R u /home/u/.cache; mount -t tmpfs -o size=300M,mode=755 none $C; [ -z "${USER_:-}" ] || chown u $C; NOT="f-big" t "full while it builds" 11 $I f-big; umount $C; rmdir $C
mkdir -p /var/cache/pacman/pkg; mount -t tmpfs -o size=5M none /var/cache/pacman/pkg; mkdir -p /srv/own; python3 -I /t/repo.py make /srv/own o-large 1-1 40; setsid python3 -I /t/repo.py serve /srv/own 8089 > /dev/null 2>&1 &
sleep 2; NOT=o-large t "full while pacman downloads" 11 $I o-large; umount /var/cache/pacman/pkg
if [ -z "${USER_:-}" ]; then mount -t tmpfs -o size=1M none $C 2>/dev/null || { mkdir -p $C; mount -t tmpfs -o size=1M none $C; }; t "no room at all" 11 $I f-big; umount $C; rmdir $C; fi
echo "--- lock"
touch /var/lib/pacman/db.lck; out=$(${AS:-} $I f-ok 2>&1 < /dev/null); c=$?; [ -e /var/lib/pacman/db.lck ] || echo "WRONG the lock is gone"; rm -f /var/lib/pacman/db.lck; NOT=f-ok SAYS="database is locked" check "left behind by somebody" 10 $c "$out"
python3 -c "import time; f=open('/var/lib/pacman/db.lck','w'); time.sleep(6); import os; os.unlink('/var/lib/pacman/db.lck')" & HAS=f-ok SAYS="Waiting" t "somebody else for a while" 0 $I f-ok
echo "--- two at once"
for i in 1 2; do ${AS:-} $I f-dep > /tmp/two-$i 2>&1 < /dev/null & w[$i]=$!; done; wait ${w[1]}; a=$?; wait ${w[2]}; b=$?; quiet; HAS="f-dep f-lib" NOT="tree f-tool" check "the same" "0 0" "$a $b" "$(tail -n 25 /tmp/two-1 /tmp/two-2)"
drop f-dep f-lib; ${AS:-} $I f-dep > /tmp/two-1 2>&1 < /dev/null & w1=$!; ${AS:-} $I f-slow > /tmp/two-2 2>&1 < /dev/null & w2=$!; ${AS:-} $I f-split f-new > /tmp/two-3 2>&1 < /dev/null; c=$?; wait $w1; a=$?
pacman -Q tree > /dev/null && echo "      the tools wait for the last one"; kill -INT $w2; wait $w2; b=$?; quiet; HAS="f-dep f-split f-new" NOT="tree f-tool f-slow" check "three others" "0 130 0" "$a $b $c" "$(tail -n 25 /tmp/two-*)"
echo "--- cut off"
# The program that becomes root writes down its own pid first, so that just that one is ended. Only with sudo.
if [ -n "${USER_:-}" ]; then
cat > /usr/local/bin/noted <<'N'
#!/bin/sh
exec sudo sh -c 'echo $$ > /run/root-part; exec "$@"' - "$@"
N
chmod 755 /usr/local/bin/noted
drop f-dep f-lib; ${AS:-} timeout --preserve-status -s INT 25 simaur install --yes --sudo noted f-dep f-slow > /tmp/two-1 2>&1 < /dev/null & w1=$!; for i in $(seq 100); do pacman -Q tree > /dev/null 2>&1 && break; sleep .2; done; sleep 1
p=$(cat /run/root-part); grep -q as-root /proc/$p/cmdline && kill -9 $p; wait $w1; echo "      as root killed: code $?"; tail -4 /tmp/two-1; sleep 1; rm -f /var/lib/pacman/db.lck; ls -A /var/cache/simaur; pacman -Q tree
fi
HAS=f-other NOT=tree t "the next one cleans up" 0 $I f-other
echo "--- lists"
python3 -I /t/repo.py make /srv/own tree 99-1 0; pacman -S --noconfirm core/tree > /dev/null 2>&1 || pacman -S --noconfirm extra/tree > /dev/null 2>&1; pacman -Q tree
python3 -I - <<'P'
import sys, json; src = open('/t/aur.py').read().split("if sys.argv[1]")[0]; sys.argv = ['', 'x']; exec(src)
open('/tmp/r.py', 'w').write(open('/t/recipes.py').read().split('\n')[1] + "\nadd('f-newer-tree', p('f-newer-tree', more='depends=(\"tree>=99\")'))\nadd('f-low', p('f-low', ver='1')); add('f-app2', p('f-app2', more='depends=(cowsay)')); add('f-app', p('f-app', more='depends=(tree)'))\n"); setup('/tmp/r.py')
P
SAYS="pacman -Syu" NOT=f-newer-tree t "needs a newer one of what's there" 13 $I f-newer-tree; HAS=f-app t "the old one does" 0 $I f-app; t "a newer one in the repository" 0 $I tree
SAYS="up to date" t "with an old one" 0 $I tree f-app; pacman -Q tree
mv /var/lib/pacman/sync /var/lib/pacman/away; mkdir /var/lib/pacman/sync; SAYS="pacman -Syu" NOT=cowsay t "no lists at all" 13 $I cowsay; SAYS="pacman -Syu" NOT=f-app2 t "no lists, and it needs one of theirs" 13 $I f-app2; rmdir /var/lib/pacman/sync; mv /var/lib/pacman/away /var/lib/pacman/sync
bsdtar -xOf /srv/own/own.db.tar.gz > /dev/null; for v in 3-1; do python3 -I /t/repo.py make /tmp/new f-low $v 0; done; cp /srv/own/own.db.tar.gz /var/lib/pacman/sync/own.db; pacman -U --noconfirm /tmp/new/f-low-3-1-any.pkg.tar.zst > /dev/null 2>&1; pacman -Q f-low
SAYS="up to date" t "newer than the AUR's" 0 $I f-low; NEVER="f-low" t "no update for it" 0 simaur updates --json; pacman -Q f-low
over
