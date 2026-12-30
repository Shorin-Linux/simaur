# What a broken VAUR costs. In a root without a network of its own, with makepkg's needs there. STATES="…": only some of them.
. /t/lib.sh
pacman -S --noconfirm --needed bc jq python iproute2 bubblewrap > /dev/null 2>&1; command -v bc jq ip bwrap > /dev/null || echo "TOOLS ARE MISSING"
cat > /tmp/recipes.py <<'P'
def p(name, more='', ver='1'): return f"pkgname={name}\npkgver={ver}\npkgrel=1\npkgdesc='Test'\narch=(any)\nurl=https://example.org\nlicense=(MIT)\n{more}\npackage() {{ install -Dm644 /dev/null \"$pkgdir/usr/share/{name}/x\"\n}}\n"
add('v-a', p('v-a', 'depends=(v-b)'), status='safe'); add('v-b', p('v-b', 'depends=(v-c)'), status='safe'); add('v-c', p('v-c'), status='safe'); add('v-other', p('v-other'), status='safe')
import shutil
for n in ('v-a', 'v-b', 'v-c'): shutil.copytree(f'{R}/work/{n}', f'{R}/work/bad-{n}'); vaur[n]['Bad'] = commit(f'{R}/work/bad-{n}', {'.SRCINFO': 'pkgbase = nothing\n\tpkgver = \n'}, f'{R}/vaur/v-invalid-{n}.git')
P
rm -rf /srv/aur; python3 -I /t/aur.py setup /tmp/recipes.py
echo "nameserver 127.0.0.1" > /tmp/resolv; mount --bind /tmp/resolv /etc/resolv.conf
at() { grep -v "aur.arch\|vaur" /etc/hosts > /tmp/h; { cat /tmp/h; echo "127.0.0.1 aur.archlinux.org code.example.org"; [ -z "$1" ] || echo "$1 vaur.butterfly.so"; } > /etc/hosts; }
at 127.0.0.2
ip link add d0 type dummy && ip addr add 192.0.2.1/24 dev d0 && ip link set d0 up
AUR_AT=::ffff:127.0.0.1 setsid python3 -I /t/aur.py serve > /tmp/serve.log 2>&1 & setsid python3 -I /t/vaur.py > /tmp/vaurpy.log 2>&1 &
for i in $(seq 100); do curl -s https://aur.archlinux.org/ -o /dev/null && curl -s https://vaur.butterfly.so/ -o /dev/null && break; sleep .1; done
# Older ones, for the updates.
mkdir -p /tmp/old; for n in v-a v-b v-c; do mkdir /tmp/old/$n; sed 's/^pkgver=.*/pkgver=0/' /srv/aur/work/$n/PKGBUILD > /tmp/old/$n/PKGBUILD; chmod -R 777 /tmp/old; (cd /tmp/old/$n; setpriv --reuid 65534 --regid 65534 --clear-groups env HOME=/tmp makepkg -d > /dev/null 2>&1); done
old() { pacman -U --noconfirm /tmp/old/*/*.pkg.tar.zst > /dev/null 2>&1; }; none() { pacman -Rns --noconfirm v-a v-b v-c > /dev/null 2>&1; }
run() { local a=$EPOCHREALTIME c; "$@" > /tmp/said 2>&1 < /dev/null; c=$?; local b=$EPOCHREALTIME; printf '%5.1f%s' "$(bc <<< "($b - $a)")" "$([ $c = 0 ] || echo "!$c")"; [ $c = 0 ] || cp /tmp/said /tmp/wrong-$name-$2; }
printf '%-22s %7s %7s %7s %7s %7s  %s\n' state plan fetch install updates update verdicts
one() { local name=$1 host=$2 mode=$3; echo $mode > /tmp/vaur-mode; at "$host"; rm -f /tmp/dns-silent; [ $mode != silent ] || touch /tmp/dns-silent
  [ -z "${STATES:-}" ] || [[ " $STATES " = *" $name "* ]] || return 0
  none; rm -rf /tmp/f; : > /tmp/vaur.log
  local a b c d e v w; a=$(run simaur plan --json v-a); v=$(head -1 /tmp/said | jq -r '[.aur[] | .verdict + "@" + (.url | split("/")[2] | split(".")[0])] | group_by(.) | map("\(length) \(.[0])") | join(", ")'); b=$(run simaur fetch v-a /tmp/f); c=$(run simaur install --yes v-a); w=$(grep -c "无\|unavailable\|rating" /tmp/said)
  [ "$(pacman -Q v-a v-b v-c 2>/dev/null | grep -c " 1-1")" = 3 ] || c+="?"; none; old; d=$(run simaur updates); [ "$(grep -c -- "-> 1-1" /tmp/said)" = 3 ] || d+="?"; e=$(run simaur update --yes); [ "$(pacman -Q v-a v-b v-c | grep -c " 1-1")" = 3 ] || e+="?"
  printf '%-22s %7s %7s %7s %7s %7s  %s\n' "$name" "$a" "$b" "$c" "$d" "$e" "$v"; none; }
one good 127.0.0.2 ok
one refused 127.0.0.3 ok; one no-such-name "" ok; one wrong-certificate 127.0.0.2 cert; one status-500 127.0.0.2 500; one html-with-200 127.0.0.2 html; one half-json 127.0.0.2 cut; one half-answer 127.0.0.2 short; one safe-without-commit 127.0.0.2 nocommit
one no-route 198.51.100.1 ok; one lost-packets 192.0.2.7 ok; one no-tls-answer 127.0.0.2 tls; one dns-silent "" silent; one accepts-and-hangs 127.0.0.2 hang; one trickles 127.0.0.2 trickle
one git-500 127.0.0.2 g500; one git-dropped 127.0.0.2 gdrop; one git-404 127.0.0.2 g404; one git-no-commit 127.0.0.2 gcommit; one git-other-base 127.0.0.2 gbase; one git-invalid 127.0.0.2 ginvalid; one git-hangs 127.0.0.2 ghang; one git-trickles 127.0.0.2 gtrickle
# Gone between fetch and install.
echo ok > /tmp/vaur-mode; at 127.0.0.2; rm -rf /tmp/f; none; simaur fetch v-a /tmp/f > /dev/null 2>&1; at 127.0.0.3; name=gone-between; echo "gone between fetch and install: $(run simaur install --yes --from /tmp/f) s, $(pacman -Q v-a v-b v-c | grep -c " 1-1") of 3 there"
for f in /tmp/wrong-*; do [ ! -e "$f" ] || { echo "== $f"; tail -5 "$f"; }; done
