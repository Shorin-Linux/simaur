# The user's own settings for makepkg. WITH=bubblewrap or not.
. /t/lib.sh; start "$WITH"; I="simaur install --yes"
is() { n=$((n + 1)); if [ "$2" = "$3" ]; then echo "ok    $1"; else bad=$((bad + 1)); echo "WRONG $1: $2 for $3"; fi; }
cat > /tmp/s.py <<'P'
exec(open('/t/recipes.py').read().split('\n')[1])
add('s-app', p('s-app', build='echo "C=$CFLAGS= M=$MAKEFLAGS= R=$RUSTFLAGS= D=$PKGDEST= O=${OPTIONS[*]}= B=${BUILDENV[*]}="'))
P
python3 -I /t/aur.py setup /tmp/s.py; useradd -m b
cp /etc/passwd /tmp/passwd; cat > /tmp/my.conf <<'P'
CFLAGS="$CFLAGS
 -DMINE='a b'"; MAKEFLAGS=-j3; export PACKAGER='Me Myself <me@example.org>'; OPTIONS+=(!strip); BUILDENV=(ccache sign); PKGDEST=/tmp/elsewhere; DLAGENTS=('https::/usr/bin/false')
id -u > /tmp/who; echo noise; [[ -e /none ]] && x=1
P
who() { pacman -Qi s-app | sed -n 's/^Packager *: //p'; }
NEVER="MINE|M=-j3=" HAS=s-app t "without" 0 $I s-app; is "packager" "$(who)" "simaur <simaur@localhost>"; drop s-app
SAYS=" -DMINE='a b'.*= M=-j3=.*!strip.*!debug= B=!distcc.*!sign=" NEVER="elsewhere|noise" HAS=s-app t "with it" 0 $I --makepkg-conf /tmp/my.conf s-app; is "packager" "$(who)" "Me Myself <me@example.org>"; is "read by an ordinary user" "$([ "$(cat /tmp/who)" -gt 1000 ] && echo yes)" yes; drop s-app; rm /tmp/who
HAS=s-app t "as b" 0 $I --user b --makepkg-conf /tmp/my.conf s-app; is "read by b" "$(cat /tmp/who)" "$(id -u b)"; drop s-app
cd /tmp; chmod 600 my.conf; SAYS="my.conf can't be read" t "only for root" 2 $I --makepkg-conf my.conf s-app; chmod 644 my.conf; HAS=s-app t "a path from here" 0 $I --makepkg-conf my.conf s-app; drop s-app
echo "CFLAGS='" > bad.conf; SAYS="valid" t "not valid" 2 $I --makepkg-conf bad.conf s-app; t "isn't there" 2 $I --makepkg-conf /none s-app; t "a folder" 2 $I --makepkg-conf /etc s-app
echo "sleep 60" > slow.conf; t "takes for ever" 2 timeout 30 $I --makepkg-conf slow.conf s-app
over
