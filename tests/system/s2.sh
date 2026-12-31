# What comes out of a build isn't what was expected. The projects are near, so nothing is shut in.
. /t/lib.sh; apart; start ""; I="simaur install --yes"; export KEEPS=made; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
since() { pacman -Qi "$1" | grep "Build Date"; }
echo "--- a project that was put back"
HAS=f-proj-git NEVER="the version of" t "the first one" 0 $I f-proj-git; more "commit(R + '/codework/proj', {'a': '2'}, R + '/code/proj.git')"; HAS=f-proj-git t "a new commit" 0 simaur update --yes; v=$(pacman -Q f-proj-git)
more "shutil.rmtree(R + '/codework/proj'); commit(R + '/codework/proj', {'a': '9'}, R + '/code/proj.git')"
SAYS="f-proj-git was built as r1[.].*older than the installed r2" t "built, and older" 8 simaur update --yes; is "the installed one stays" "$(pacman -Q f-proj-git)" "$v"
SAYS="up to date" NEVER="building" t "not again for nothing" 0 simaur update --yes; SAYS="up to date" NEVER="building" t "neither by its name" 0 $I f-proj-git
cat /var/cache/simaur/made /home/u/.cache/simaur/made 2>/dev/null
more "commit(R + '/codework/proj', {'a': '10'}, R + '/code/proj.git'); commit(R + '/codework/proj', {'a': '11'}, R + '/code/proj.git')"; SAYS="installed: f-proj-git" t "once there's something newer it goes on" 0 simaur update --yes; is "it's that one" "$(pacman -Q f-proj-git | cut -d. -f1)" "f-proj-git r3"
more "shutil.rmtree(R + '/codework/proj'); commit(R + '/codework/proj', {'a': '20'}, R + '/code/proj.git')"; SAYS="installed: f-proj-git" t "an older one if it's wanted" 0 $I --rebuild f-proj-git; is "it's that one" "$(pacman -Q f-proj-git | cut -d. -f1)" "f-proj-git r1"; SAYS="up to date" t "and that's the newest" 0 simaur updates
more "commit(R + '/codework/proj', {'a': '21'}, R + '/code/proj.git')"; SAYS="installed: f-proj-git" t "and on it goes" 0 simaur update --yes
more "
i = 100
while True:
    shutil.rmtree(R + '/codework/proj'); i += 1
    if commit(R + '/codework/proj', {'a': str(i)}, R + '/code/proj.git')[:7].isdigit(): break"
SAYS="which is older than" t "put back to one that looks like a day" 8 simaur update --yes; SAYS="up to date" NEVER="building" t "that one is known again as well" 0 simaur update --yes; drop f-proj-git
echo "--- a change while it's built"
aur <<'P'
commit(R + '/codework/late', {'a': '1'}, R + '/code/late.git')
add('z-late-git', p('z-late-git', ver='5', build='touch /tmp/late-is-built 2> /dev/null || :; for i in $(seq 100); do [ ! -e /tmp/late-waits ] || sleep .1; done', more='source=(git+https://code.example.org/late.git)\nsha256sums=(SKIP)\npkgver() { cat late/v; }'))
P
more "commit(R + '/codework/late', {'v': '6'}, R + '/code/late.git')"; HAS=z-late-git t "the first one" 0 $I z-late-git
more "commit(R + '/codework/late', {'v': '4'}, R + '/code/late.git')"; rm -f /tmp/late-is-built; touch /tmp/late-waits; (for i in $(seq 300); do [ -e /tmp/late-is-built ] && break; sleep .1; done; more "commit(R + '/codework/late', {'v': '7'}, R + '/code/late.git')"; rm /tmp/late-waits) & SAYS="built as 4-1" t "it's older, and changes meanwhile" 8 simaur update --yes; wait $!
SAYS="installed: z-late-git" t "that isn't missed" 0 simaur update --yes; is "it's that one" "$(pacman -Q z-late-git)" "z-late-git 7-1"
echo "--- a new state under the same version"
aur <<'P'
commit(R + '/codework/same', {'a': '1'}, R + '/code/same.git')
add('z-same-git', p('z-same-git', 'install -Dm644 "$srcdir/same/a" "$pkgdir/usr/share/z-same-git/a"', ver='5', more='source=(git+https://code.example.org/same.git)\nsha256sums=(SKIP)\npkgver() { echo 5; }'))
P
HAS=z-same-git t "the first one" 0 $I z-same-git; b=$(since z-same-git); sleep 1.1; more "commit(R + '/codework/same', {'a': '2'}, R + '/code/same.git')"
SAYS="installed: z-same-git" t "the new state is installed" 0 simaur update --yes; is "it's the new one" "$(cat /usr/share/z-same-git/a)" 2; [ "$b" != "$(since z-same-git)" ] || { bad=$((bad + 1)); echo "WRONG it wasn't installed"; }; SAYS="up to date" t "that's it" 0 simaur update --yes
aur <<'P'
commit(R + '/codework/bare', {'a': '1'}, R + '/code/bare.git')
add('z-bare-git', p('z-bare-git', 'install -Dm644 "$srcdir/bare/a" "$pkgdir/usr/share/z-bare-git/a"', ver='5', more='source=(git+https://code.example.org/bare.git)\nsha256sums=(SKIP)'))
P
HAS=z-bare-git t "one whose recipe doesn't even look" 0 $I z-bare-git; SAYS="up to date" NEVER="building" t "once is enough" 0 $I z-bare-git; sleep 1.1; more "commit(R + '/codework/bare', {'a': '2'}, R + '/code/bare.git')"
SAYS="installed: z-bare-git" t "the new state is installed" 0 simaur update --yes; is "it's the new one" "$(cat /usr/share/z-bare-git/a)" 2; SAYS="up to date" t "that's it" 0 simaur update --yes
sleep 1.1; more "commit(R + '/codework/bare', {'a': '3'}, R + '/code/bare.git')"; SAYS="installed: z-bare-git" t "nor does it take an update" 0 $I z-bare-git; is "it's the third one" "$(cat /usr/share/z-bare-git/a)" 3
SAYS="up to date" NEVER="building" t "nor is it built twice" 0 simaur update --yes; past() { more "GIT.update({'GIT_COMMITTER_DATE': '@1000000000 +0000', 'GIT_AUTHOR_DATE': '@1000000000 +0000'}); commit(R + '/codework/$1', {'a': '$2'}, R + '/code/$1.git')"; }
past bare 4; SAYS="z-bare-git" t "a commit from long ago that only came now is seen" 0 simaur updates; SAYS="installed: z-bare-git" t "and installed" 0 simaur update --yes; is "it's the fourth one" "$(cat /usr/share/z-bare-git/a)" 4; SAYS="up to date" NEVER="building" t "once" 0 simaur update --yes
echo "--- what others have built, of which only the day is known"
rm -f /var/cache/simaur/made /home/u/.cache/simaur/made; SAYS="up to date" NEVER="building" t "nothing is newer than that" 0 simaur update --yes; sleep 1.1; more "commit(R + '/codework/bare', {'a': '5'}, R + '/code/bare.git')"; SAYS="installed: z-bare-git" t "and then something is" 0 simaur update --yes
echo "--- two of them in one run"
aur <<'P'
commit(R + '/codework/pair', {'a': '1'}, R + '/code/pair.git')
for n in 'z-pair-a-git', 'z-pair-b-git': add(n, p(n, f'install -Dm644 "$srcdir/pair/a" "$pkgdir/usr/share/{n}/a"', ver='5', more='source=(git+https://code.example.org/pair.git)\nsha256sums=(SKIP)'))
P
HAS="z-pair-a-git z-pair-b-git" t "both" 0 $I z-pair-a-git z-pair-b-git; past pair 2; SAYS="installed: z-pair-a-git z-pair-b-git" t "each is known by its commit" 0 simaur update --yes; is "they're the new ones" "$(cat /usr/share/z-pair-{a,b}-git/a | xargs)" "22"; SAYS="up to date" NEVER="building" t "both only once" 0 simaur update --yes
echo "--- the AUR answers, but not about each"
seen() { "$@" 2> /dev/null | python3 -Ic 'import json, sys; j = json.load(sys.stdin); print(*(n["name"] for n in j.get("updates", [])), "|", *j["unchecked"])'; }
own="z-bare-git z-late-git z-pair-a-git z-pair-b-git z-same-git"; more "commit(R + '/codework/bare', {'a': '6'}, R + '/code/bare.git')"
forget() { rm -f /var/cache/simaur/recipes /home/u/.cache/simaur/recipes; }; forget
for c in 429 500 502 0; do echo "$c .*" > /tmp/git-bad; SAYS="5 installed packages couldn't be checked for newer versions: $own" NEVER="up to date" t "$c for the recipes" 0 simaur updates; is "the same for programs" "$(seen simaur updates --json)" "| $own"; done
SAYS="未能检查 5 个已安装的软件包是否有新版本：$own" NEVER="最新版本。" t "in Chinese" 0 env LC_ALL=zh_CN.UTF-8 simaur updates
SAYS="couldn't be checked" NEVER="building|up to date" t "neither does an update say more" 0 simaur update --yes; is "nor to programs" "$(seen simaur update --yes --json)" "| $own"
SAYS="1 installed package couldn't be checked for newer versions: z-bare-git" NEVER="building|up to date" t "nor is one named that's there" 0 $I z-bare-git; is "or to programs" "$(seen $I --json z-bare-git)" "| z-bare-git"
HAS=tree SAYS="z-bare-git" t "others are installed all the same" 0 $I z-bare-git tree; SAYS="up to date: tree$" NEVER="up to date: .*z-bare" t "beside one of which it's known" 0 $I z-bare-git tree; drop tree
aur <<'P'
n = 'z-pair-a-git'; add(n, p(n, f'install -Dm644 "$srcdir/pair/a" "$pkgdir/usr/share/{n}/a"', ver='6', more='source=(git+https://code.example.org/pair.git)\nsha256sums=(SKIP)'))
P
echo "502 z-(bare|late|pair-b|same)-git" > /tmp/git-bad; is "one that's known stays" "$(seen simaur updates --json)" "z-pair-a-git | ${own/z-pair-a-git /}"; SAYS="installed: z-pair-a-git" t "and is installed" 0 simaur update --yes; is "it's that one" "$(pacman -Q z-pair-a-git)" "z-pair-a-git 6-1"
rm /tmp/git-bad; is "once there are answers it's all known" "$(seen simaur updates --json)" "z-bare-git |"; mv /srv/aur/code/bare.git /srv/aur/code/gone.git; is "the project itself can't be asked" "$(seen simaur updates --json)" "| z-bare-git"; mv /srv/aur/code/gone.git /srv/aur/code/bare.git
SAYS="installed: z-bare-git" t "and then it's installed" 0 simaur update --yes; is "it's that one" "$(cat /usr/share/z-bare-git/a)" 6; SAYS="all AUR packages are up to date" NEVER="couldn't be checked" t "that's all" 0 simaur update --yes
echo "--- a recipe that promises more than it makes"
aur <<'P'
add('z-ver', p('z-ver', ver='1'), srcinfo="pkgbase = z-ver\n\tpkgver = 7\n\tpkgrel = 1\n\tarch = any\n\npkgname = z-ver\n")
P
HAS=z-ver SAYS="the version of z-ver is 1-1, which isn't the 7-1 of its build files" t "it's installed" 0 $I z-ver; SAYS="up to date" NEVER="building" t "once is enough" 0 $I z-ver; SAYS="up to date" t "there's nothing newer" 0 simaur updates; rm -f /var/cache/simaur/made /home/u/.cache/simaur/made
SAYS="installed: z-ver" t "without the cache it's built once more" 0 simaur update --yes; SAYS="up to date" t "and then not again" 0 simaur update --yes
aur <<'P'
add('z-ver', p('z-ver', ver='8'))
P
SAYS="installed: z-ver" t "another recipe is something new" 0 simaur update --yes; is "it's that one" "$(pacman -Q z-ver)" "z-ver 8-1"
over
