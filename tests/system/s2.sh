# What comes out of a build isn't what was expected. The projects are near, so nothing is shut in.
. /t/lib.sh; apart; start ""; I="simaur install --yes"; export KEEPS=made; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
R="exec(open('/t/recipes.py').read().split('\n')[1])"; aur() { { echo "$R"; cat; } > /tmp/s.py; python3 -I /t/aur.py setup /tmp/s.py; }
more() { echo "src = open('/t/aur.py').read().split('if sys.argv[1]')[0]; exec(src); $1" > /tmp/more.py; python3 -I /tmp/more.py; }
is() { n=$((n + 1)); if [ "$2" = "$3" ]; then echo "ok    $1"; else bad=$((bad + 1)); echo "WRONG $1: $2 for $3"; fi; }
since() { pacman -Qi "$1" | grep "Build Date"; }
echo "--- a project that was put back"
HAS=f-proj-git t "the first one" 0 $I f-proj-git; more "commit(R + '/codework/proj', {'a': '2'}, R + '/code/proj.git')"; HAS=f-proj-git t "a new commit" 0 simaur update --yes; v=$(pacman -Q f-proj-git)
more "shutil.rmtree(R + '/codework/proj'); commit(R + '/codework/proj', {'a': '9'}, R + '/code/proj.git')"
SAYS="f-proj-git was built as r1[.].*older than the installed r2" t "built, and older" 8 simaur update --yes; is "the installed one stays" "$(pacman -Q f-proj-git)" "$v"
SAYS="up to date" NEVER="building" t "not again for nothing" 0 simaur update --yes; SAYS="up to date" NEVER="building" t "neither by its name" 0 $I f-proj-git
cat /var/cache/simaur/made /home/u/.cache/simaur/made 2>/dev/null
more "commit(R + '/codework/proj', {'a': '10'}, R + '/code/proj.git'); commit(R + '/codework/proj', {'a': '11'}, R + '/code/proj.git')"; SAYS="installed: f-proj-git" t "once there's something newer it goes on" 0 simaur update --yes; is "it's that one" "$(pacman -Q f-proj-git | cut -d. -f1)" "f-proj-git r3"
more "shutil.rmtree(R + '/codework/proj'); commit(R + '/codework/proj', {'a': '20'}, R + '/code/proj.git')"; SAYS="installed: f-proj-git" t "an older one if it's wanted" 0 $I --rebuild f-proj-git; is "it's that one" "$(pacman -Q f-proj-git | cut -d. -f1)" "f-proj-git r1"; SAYS="up to date" t "and that's the newest" 0 simaur updates
echo "--- a new state under the same version"
aur <<'P'
commit(R + '/codework/same', {'a': '1'}, R + '/code/same.git')
add('z-same-git', p('z-same-git', 'install -Dm644 "$srcdir/same/a" "$pkgdir/usr/share/z-same-git/a"', ver='5', more='source=(git+https://code.example.org/same.git)\nsha256sums=(SKIP)\npkgver() { echo 5; }'))
P
HAS=z-same-git t "the first one" 0 $I z-same-git; b=$(since z-same-git); sleep 1.1; more "commit(R + '/codework/same', {'a': '2'}, R + '/code/same.git')"
SAYS="installed: z-same-git" t "the new state is installed" 0 simaur update --yes; is "it's the new one" "$(cat /usr/share/z-same-git/a)" 2; [ "$b" != "$(since z-same-git)" ] || { bad=$((bad + 1)); echo "WRONG it wasn't installed"; }; SAYS="up to date" t "that's it" 0 simaur update --yes
echo "--- a recipe that promises more than it makes"
aur <<'P'
add('z-ver', p('z-ver', ver='1'), srcinfo="pkgbase = z-ver\n\tpkgver = 7\n\tpkgrel = 1\n\tarch = any\n\npkgname = z-ver\n")
P
HAS=z-ver t "it's installed" 0 $I z-ver; SAYS="up to date" NEVER="building" t "once is enough" 0 $I z-ver; SAYS="up to date" t "there's nothing newer" 0 simaur updates; rm -f /var/cache/simaur/made /home/u/.cache/simaur/made
SAYS="installed: z-ver" t "without the cache it's built once more" 0 simaur update --yes; SAYS="up to date" t "and then not again" 0 simaur update --yes
aur <<'P'
add('z-ver', p('z-ver', ver='8'))
P
SAYS="installed: z-ver" t "another recipe is something new" 0 simaur update --yes; is "it's that one" "$(pacman -Q z-ver)" "z-ver 8-1"
over
