# Sources that are kept, as the user u in the VM. First without a sandbox and with servers of our own, then in one with real ones.
. /t/lib.sh; start ""; AS="bash /t/as_u.sh"; I="simaur install --yes --keep-sources"; export KEEPS=sources; C=/home/u/.cache/simaur; O=$C/sources-open
is() { n=$((n + 1)); if [ "$2" = "$3" ]; then echo "ok    $1"; else bad=$((bad + 1)); echo "WRONG $1: $2 for $3"; fi; }
got() { grep -c "GET /files/k.bin" /tmp/aur.log; }; list() { ls -A $1 2>/dev/null | sort | tr '\n' ' '; }
mk() { cat > /tmp/k.py <<P
exec(open('/t/recipes.py').read().split('\n')[1])
import hashlib
os.makedirs(R + '/files', exist_ok=True); b = b'$2' * 1000; open(R + '/files/k.bin', 'wb').write(b)
commit(R + '/codework/proj', {'a': '1'}, R + '/code/proj.git'); commit(R + '/codework/other', {'a': 'other'}, R + '/code/other.git')
add('k-app', {'PKGBUILD': p('k-app', ver='$1', body='${5:-}', build='grep -q "$2" k.bin; grep -q "$4" proj/a; $6', more=f'source=(https://code.example.org/files/k.bin fix.patch proj::git+https://code.example.org/$3.git)\nsha256sums=({hashlib.sha256(b).hexdigest()} SKIP SKIP)'), 'fix.patch': 'x'})
P
sed -i 's/^exec/import os\nexec/' /tmp/k.py; python3 -I /t/aur.py setup /tmp/k.py; : > /tmp/aur.log; }
mk 1 old proj 1; HAS=k-app t "the first time" 0 $I k-app; is "it's kept" "$(list $O/k-app)" "k.bin proj "; is "was fetched" "$(got)" 1; drop k-app
SAYS="Found k.bin" NEVER="Downloading" HAS=k-app t "again" 0 $I k-app; is "wasn't fetched" "$(got)" 1; is "it's kept" "$(list $O/k-app)" "k.bin proj "; drop k-app
t "without the option" 0 simaur install --yes k-app; is "fetched" "$(got)" 2; is "what's kept stays" "$(list $O/k-app)" "k.bin proj "
mk 2 new proj 1; HAS=k-app t "the same name, but another file" 0 simaur update --yes --keep-sources; is "fetched once" "$(got)" 1; is "the new one's kept" "$(grep -c new $O/k-app/k.bin)" 1
mk 3 new other other; HAS=k-app t "a project that has moved" 0 simaur update --yes --keep-sources; is "it's that one" "$(git -c safe.directory='*' -C $O/k-app/proj config remote.origin.url)" "https://code.example.org/other.git"; drop k-app
echo rubbish > $O/k-app/k.bin; rm -rf $O/k-app/proj/objects; touch $O/k-app/more; chown -R u: $O; HAS=k-app t "damaged" 0 $I k-app; is "it's whole again" "$(list $O/k-app)" "k.bin proj "; drop k-app
rm -rf $O/k-app; mkdir /home/u/mine; echo x > /home/u/mine/k.bin; ln -s /home/u/mine $O/k-app; chown -hR u: $O /home/u/mine; HAS=k-app t "a link in its place" 0 $I k-app; is "where it leads nothing changes" "$(cat /home/u/mine/k.bin)" x; rm $O/k-app; drop k-app
mk 4 new proj 1 "" "echo here; sleep 100"; t "^C while it's built" 130 timeout --preserve-status -s INT 12 $I k-app; is "it's kept" "$(list $O/k-app)" "k.bin proj "
mk 5 new proj 1 "" "false"; t "can't be built" 8 $I k-app; is "it's kept" "$(list $O/k-app)" "k.bin proj "; is "built once" "$(got)" 0
mk 6 new proj 1; rm -f /srv/aur/files/k.bin; HAS=k-app t "it isn't there any more, but here" 0 $I k-app; drop k-app
AS= t "as root" 2 simaur install --yes --keep-sources k-app
AS= ; (bash /t/as_u.sh $I k-app > /tmp/one 2>&1 & bash /t/as_u.sh $I k-app > /tmp/two 2>&1; wait); is "two at once" "$(pacman -Q k-app)" "k-app 6-1"; is "it's kept" "$(list $O/k-app)" "k.bin proj "; is "nothing else" "$(ls $C | tr '\n' ' ')" "sources-open "; drop k-app; AS="bash /t/as_u.sh"
echo "--- sandbox"; pacman -S --noconfirm --needed bubblewrap > /dev/null 2>&1; cat > /tmp/k.py <<'P'
exec(open('/t/recipes.py').read().split('\n')[1])
add('k-real', p('k-real', build='ls; test -d tty-clock', more='source=(https://github.com/xorg62/tty-clock/archive/refs/tags/v2.3.tar.gz git+https://github.com/xorg62/tty-clock.git)\nsha256sums=(SKIP SKIP)'))
P
python3 -I /t/aur.py setup /tmp/k.py
SAYS="Downloading v2.3" HAS=k-real t "the first time" 0 $I --sandbox k-real; is "it's kept" "$(list $C/sources/k-real)" "tty-clock v2.3.tar.gz "; drop k-real
SAYS="Found v2.3.tar.gz" NEVER="Downloading|Cloning into bare" HAS=k-real t "again" 0 $I --sandbox k-real; is "it's kept" "$(list $C/sources/k-real)" "tty-clock v2.3.tar.gz "; is "each on its own" "$(list $O)" "k-app "
over
