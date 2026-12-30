# Why something is there, and what goes into one transaction. WITH=bubblewrap or not.
. /t/lib.sh; start "$WITH"
[ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
I="simaur install --yes"
rec() { cat > /tmp/r.py; { echo 'def p(name, more="", ver="1", build=""): return f"pkgname={name}\npkgver={ver}\npkgrel=1\npkgdesc=Test\narch=(any)\nurl=https://example.org\nlicense=(MIT)\n{more}\nbuild() {{ :\n{build}\n}}\npackage() {{ install -Dm644 /dev/null \"$pkgdir/usr/share/{name}/x\"\n}}\n"'
  echo 'def two(ver): return f"pkgbase=r-app\npkgname=(r-app r-app-data)\npkgver={ver}\npkgrel=1\narch=(any)\nlicense=(MIT)\npackage_r-app() {{ depends=(r-app-data={ver}); install -Dm644 /dev/null \"$pkgdir/usr/share/r-app\"; }}\npackage_r-app-data() {{ depends=(r-app={ver}); install -Dm644 /dev/null \"$pkgdir/usr/share/r-app-data\"; }}\n"'; cat /tmp/r.py; } > /tmp/r2.py; python3 -I /t/aur.py setup /tmp/r2.py; }
why() { pacman -Qi "$1" 2>/dev/null | sed -n 's/^Install Reason *: //p' | grep -q "$2" || { bad=$((bad + 1)); echo "WRONG $1 isn't $2: $(pacman -Qi "$1" 2>&1 | grep "Reason\|error")"; }; }
trans() { local w=$1; shift; : > /var/log/pacman.log; "$@"; local c; c=$(grep -c "transaction started" /var/log/pacman.log); [ "$c" = "$w" ] || { bad=$((bad + 1)); echo "WRONG $c transactions for $w"; }; }
rec <<'P'
add('r-slow', p('r-slow', 'makedepends=(tree)', build='sleep 600')); add('r-lib', p('r-lib')); add('r-own', p('r-own')); add('r-dep', p('r-dep'))
add('r-app', two('1')); add('r-one', p('r-one', 'depends=(r-two=1)')); add('r-two', p('r-two')); add('r-ring-a', p('r-ring-a', 'depends=(r-ring-b)')); add('r-ring-b', p('r-ring-b', 'depends=(r-ring-a)'))
add('r-uses', p('r-uses', 'depends=(r-dep)'))
P
drop tree cowsay
# A power cut has left it.
pacman -S --noconfirm --asdeps tree > /dev/null 2>&1; mkdir -p /var/cache/simaur; echo "tree 1" > /var/cache/simaur/tools
HAS=tree SAYS="marked as explicitly installed: tree" t "a tool that was left there, asked for" 0 $I tree; why tree Explicit; SAYS="up to date" t "again" 0 $I tree
pacman -D --asdeps tree > /dev/null; SAYS="Marked as explicitly installed: tree" t "the plan says it" 0 simaur plan tree; why tree "Installed as"
# Something else is being built with it.
drop tree; (exec ${AS:-} simaur install --yes r-slow > /tmp/slow 2>&1 < /dev/null) & S=$!; for i in $(seq 100); do pacman -Q tree > /dev/null 2>&1 && grep -q "Starting build" /tmp/slow && break; sleep .2; done; why tree "Installed as"
$AS simaur install --yes tree > /tmp/said 2>&1; c=$?; [ $c = 0 ] || echo "WRONG code $c: $(cat /tmp/said)"; why tree Explicit
p=$(cat /proc/$S/task/$S/children | tr ' ' '\n' | head -1); kill -INT $S 2>/dev/null; for i in $(seq 100); do [ -e /proc/$S ] || break; sleep .1; done; HAS=tree NOT=r-slow t "it stays when that ends" 0 $I tree; why tree Explicit; drop tree
HAS="r-uses r-dep" t "with a dependency" 0 $I r-uses; why r-dep "Installed as"; why r-uses Explicit; HAS="r-dep" t "asked for by name later" 0 $I r-dep; why r-dep Explicit; pacman -D --asdeps r-dep > /dev/null
HAS="r-lib r-own" trans 2 t "two of the user's own" 0 $I r-lib r-own; why r-lib Explicit
HAS="r-app r-app-data" trans 1 t "a split one that needs itself, new" 0 $I r-app; why r-app Explicit; why r-app-data "Installed as"
HAS="r-one r-two" t "two tied by their versions, new" 0 $I r-one r-two; why r-two Explicit
HAS="r-ring-a r-ring-b" trans 1 t "two that need each other" 0 $I r-ring-a; why r-ring-a Explicit; why r-ring-b "Installed as"
rec <<'P'
add('r-lib', p('r-lib', ver='2')); add('r-dep', p('r-dep', ver='2')); add('r-app', two('2')); add('r-one', p('r-one', 'depends=(r-two=2)', '2')); add('r-two', p('r-two', ver='2')); add('r-new', p('r-new', 'depends=("r-lib>=2" "r-dep>=2")'))
P
HAS="r-new" t "needs newer ones" 0 $I r-new; why r-lib Explicit; why r-dep "Installed as"; pacman -Q r-lib r-dep | grep -c " 2-1" | grep -qx 2 || echo "WRONG not updated"
trans 2 t "update" 0 simaur update --yes; [ "$(pacman -Q r-app r-app-data r-one r-two | grep -c " 2-1")" = 4 ] || { bad=$((bad + 1)); echo "WRONG not updated: $(pacman -Q | grep "^r-")"; }
why r-app Explicit; why r-app-data "Installed as"; why r-one Explicit; why r-two Explicit; pacman -Dk
over
