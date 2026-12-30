# Updates with bad ones among them, and what the command does with several names when one of them is bad.
. /t/lib.sh; start "$WITH"
[ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
I="simaur install --yes"
head='def p(name, more="", ver="1", build="", arch="any"): return f"pkgname={name}\npkgver={ver}\npkgrel=1\npkgdesc=Test\narch=({arch})\nurl=https://example.org\nlicense=(MIT)\n{more}\nbuild() {{ :\n{build}\n}}\npackage() {{ install -Dm644 /dev/null \"$pkgdir/usr/share/{name}/x\"\n}}\n"'
rec() { { echo "$head"; cat; } > /tmp/r2.py; python3 -I /t/aur.py setup /tmp/r2.py; }
rec <<'P'
for n in 'good better nodep danger invalid arch deep cyc fail gone conf old'.split(): add('u-' + n, p('u-' + n))
P
$I u-good u-better u-nodep u-danger u-invalid u-arch u-deep u-cyc u-fail u-gone u-old > /tmp/first 2>&1 || tail /tmp/first
rec <<'P'
add('u-good', p('u-good', ver='2')); add('u-better', p('u-better', 'depends=("u-good>=2")', '2')); add('u-nodep', p('u-nodep', 'depends=(no-such-thing-xyz)', '2')); add('u-evil', p('u-evil'), status='unsafe'); add('u-danger', p('u-danger', 'depends=(u-evil)', '2'))
add('u-invalid', p('u-invalid', ver='2')); info['u-invalid']['Version'] = '2-1'; commit(R + '/work/u-invalid', {'.SRCINFO': 'pkgbase = \n'}, R + '/git/u-invalid.git')
add('u-arch', p('u-arch', ver='2', arch='aarch64')); add('u-mid', p('u-mid', 'depends=("nothing-has-this>2")')); add('u-deep', p('u-deep', 'depends=(u-mid)', '2')); add('u-cyc', p('u-cyc', 'makedepends=(u-cyc2)', '2')); add('u-cyc2', p('u-cyc2', 'makedepends=("u-cyc>=2")'))
add('u-fail', p('u-fail', ver='2', build='return 1')); add('u-gone', p('u-gone', ver='2'), gone=True); add('u-new', p('u-new')); add('u-conf', p('u-conf', 'conflicts=(u-new)'))
P
SAYS="u-better 1-1 -> 2-1" t "what there is" 0 simaur updates
SHOW=1 SAYS="left out u-nodep: dependency no-such-thing-xyz" t "bad ones among them" 8 simaur update --yes
[ "$(pacman -Q u-good u-better | grep -c " 2-1")" = 2 ] && [ "$(pacman -Q u-nodep u-danger u-invalid u-arch u-deep u-cyc u-fail u-gone | grep -c " 1-1")" = 8 ] || { bad=$((bad + 1)); echo "WRONG: $(pacman -Q | grep "^u-")"; }
NOT=u-evil t "nothing new" 8 simaur update --yes
SAYS="u-evil.*danger 9" HAS="u-danger u-evil" t "unsafe, but named" 8 simaur update --yes --unsafe u-evil; pacman -Q u-danger | grep -q " 2-1" || echo "WRONG not updated"
for w in "4 no-such-package" "6 u-nodep" "15 u-invalid" "6 u-arch" "6 u-deep" "6 u-cyc" "4 u-gone" "6 u-conf"; do NOT=u-new t "with $w nothing is installed" ${w% *} $I u-new ${w#* }; done
drop u-danger; drop u-evil; NOT=u-new SAYS="unsafe" t "with an unsafe one nothing is installed" 5 $I u-new u-evil
HAS=u-new SAYS="left out no-such-package: packages not found" t "what can be is, if asked for" 4 $I --keep-going no-such-package u-new u-nodep; SAYS="up to date" t "again" 4 $I --keep-going no-such-package u-new
simaur plan --json --keep-going u-new u-nodep no-such-package u-evil 2>/dev/null | python3 -I -c "import json,sys; j=json.load(sys.stdin); print(j[\"names\"], j[\"left\"], j[\"current\"], [a[\"base\"] for a in j[\"aur\"]])"
over
