# The tests that need a whole system, which they turn upside down: only for a disposable root or a machine of its own, as root, with this folder at /t and the command in /usr/bin. SIMAUR_BOX=1 says that it's one. Each script but the helpers is a test, and WITH="bubblewrap" has it build in a sandbox.
#
# For tests with an AUR of our own. t <name> <code> <command…>: whether it ends like that, and leaves nothing behind that wasn't there. HAS="a b", NOT="c": what's to be installed afterwards and what not. SAYS, NEVER: what its words have to have or not.
[ "${SIMAUR_BOX:-}" = 1 ] || { echo "Only for a disposable system. SIMAUR_BOX=1 says that this is one." >&2; exit 2; }
export LANG=${LANG:-C.UTF-8}; bad=0; n=0
start() { [ -z "${1:-}" ] || pacman -S --noconfirm --needed $1 > /dev/null 2>&1; python3 -I /t/aur.py setup /t/recipes.py; setsid python3 -I /t/aur.py serve > /tmp/serve.log 2>&1 & AUR=$!; for i in $(seq 100); do curl -s https://aur.archlinux.org/ -o /dev/null && break; sleep .1; done; cp /etc/passwd /tmp/passwd; rm -f /tmp/evil-ran; }
state() { ls -A /var/cache/simaur /home/*/.cache/simaur /run/simaur.lock /var/lib/pacman/db.lck 2>/dev/null | grep -v "^log$\|^recipes$\|:$\|^$" | grep -v "^${KEEPS:-nothing}"; cmp /etc/passwd /tmp/passwd; ls /etc/sudoers.d | grep -v "wheel\|zz"; ps -eo pid,user,args | grep -E "f-slow-left|makepkg|as-root|bwrap --unsh.*--disable-userns" | grep -v "grep\|--cap-add ALL"; mount | grep "/etc/passwd"; ls -d /evil /root-was-here /tmp/evil-ran 2>/dev/null; }
check() { local name=$1 want=$2 c=$3 out=$4 p why=""
  [ "$c" = "$want" ] || why+=" code $c for $want;"
  for p in ${HAS:-}; do pacman -Q $p > /dev/null 2>&1 || why+=" no $p;"; done; for p in ${NOT:-}; do ! pacman -Q $p > /dev/null 2>&1 || why+=" still $p;"; done
  [ -z "${SAYS:-}" ] || grep -qE -- "$SAYS" <<< "$out" || why+=" doesn't say $SAYS;"; [ -z "${NEVER:-}" ] || ! grep -qE -- "$NEVER" <<< "$out" || why+=" says $NEVER;"
  local s; s=$(state); [ -z "$s" ] || why+=" left: $s;"
  n=$((n + 1)); if [ -z "$why" ]; then echo "ok    $name"; else bad=$((bad + 1)); echo "WRONG $name:$why"; echo "$out" | sed 's/^/      | /' | tail -${LINES_:-25}; fi; }
t() { local name=$1 want=$2 out c; shift 2; out=$(${AS:-} "$@" 2>&1 < /dev/null); c=$?; check "$name" "$want" "$c" "$out"; [ -z "${SHOW:-}" ] || echo "$out"; }
over() { echo "$n done, $bad wrong"; }
# Another program that has pacman's database, until the part that runs as root has waited for it for a while. That one is there from the beginning, so what's built first doesn't count.
held() { python3 -Ic "
import os, time
p = '/var/lib/pacman/db.lck'; f = open(p, 'w'); print(flush=True); end = time.time() + 120
def ready():
    v = set()
    for d in filter(str.isdigit, os.listdir('/proc')):
        try: v.update(open(f'/proc/{d}/cmdline', 'rb').read().split(b'\\0'))
        except OSError: pass
    return b'as-root' in v and b'/usr/bin/makepkg' not in v
since = None
while time.time() < end and not (since and time.time() - since > 6): since = (since or time.time()) if ready() else None; time.sleep(.1)
os.unlink(p)" > /tmp/held & while [ ! -s /tmp/held ]; do sleep .05; done; }
as_u() { bash /t/as_u.sh "$@"; }
drop() { pacman -Rns --noconfirm "$@" > /dev/null 2>&1; }
# Packages made here are called o-something and get a cache of their own, as others by the same name may be in the usual one.
apart() { mkdir -p /var/cache/pacman/own; find /var/cache/pacman/pkg -maxdepth 1 -type f ! -name 'o-*' -exec ln -sft /var/cache/pacman/own {} +; sed -i 's|^\[options\]|&\nCacheDir = /var/cache/pacman/own/|' /etc/pacman.conf; }
# More recipes for it, or whatever else, as lines of Python on stdin; and with "more" a change to a project.
aur() { { echo "exec(open('/t/recipes.py').read().split('\n')[1])"; cat; } > /tmp/s.py; python3 -I /t/aur.py setup /tmp/s.py; }
more() { echo "src = open('/t/aur.py').read().split('if sys.argv[1]')[0]; exec(src); $1" > /tmp/more.py; python3 -I /tmp/more.py; }
# own <name> <version> <megabytes> [install script] [line of .PKGINFO...]: a package in a repository of our own.
own() { mkdir -p /srv/own; python3 -I /t/repo.py make /srv/own "$@"; [ -n "${OWN:-}" ] || { setsid python3 -I /t/repo.py serve /srv/own 8089 > /dev/null 2>&1 & OWN=$!; sleep .5; }; }
is() { n=$((n + 1)); if [ "$2" = "$3" ]; then echo "ok    $1"; else bad=$((bad + 1)); echo "WRONG $1: $2 for $3"; fi; }
there() { pacman -Q "$@" 2>/dev/null | xargs; }
# fake <name> <version> [base]: as if it had been built here. took <from> <to>: whether the check for updates takes as many seconds; of <Python>: what j, its answer, has.
fake() { local d=/var/lib/pacman/local/$1-$2; mkdir -p $d; printf "%%%s%%\n%s\n\n" NAME $1 VERSION $2 BASE ${3:-$1} DESC x ARCH any BUILDDATE 1700000000 INSTALLDATE 1700000000 PACKAGER x SIZE 1 VALIDATION none > $d/desc; printf '%%FILES%%\n' > $d/files; }
took() { local s=$(date +%s) c; ${AS:-} simaur updates --json ${MORE:-} > /tmp/u.json 2> /tmp/u.err; c=$?; s=$(($(date +%s) - s)); [ $s -ge $1 ] && [ $s -le $2 ] && echo "$c in time" || echo "$c after $s s"; }
of() { python3 -Ic 'import json, sys; j = json.load(open("/tmp/u.json")); print(eval(sys.argv[1]))' "$1"; }
