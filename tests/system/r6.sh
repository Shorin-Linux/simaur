# Another AUR, with and without VAUR. WITH=bubblewrap or not.
. /t/lib.sh; start "$WITH"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"; I="simaur install --yes"; O="--aur https://aur2.example.org"
asked() { n=$((n + 1)); local s; s=$(cut -d' ' -f1 /tmp/aur.log | sort -u | tr '\n' ' '); if [ "$s" = "$1" ]; then echo "ok    only asked: $s"; else bad=$((bad + 1)); echo "WRONG asked $s for $1"; fi; : > /tmp/aur.log; }
: > /tmp/aur.log
HAS=f-new t "another AUR" 0 $I $O f-new; asked "aur2.example.org vaur.butterfly.so "; drop f-new
HAS="f-dep f-lib" NEVER="VAUR" t "and nothing of VAUR" 0 $I $O/ --no-vaur f-dep; asked "aur2.example.org "; drop f-dep f-lib
SAYS="1. f-dep 1-1$" t "nothing is said about verdicts" 0 simaur plan $O --no-vaur f-dep | tail -3; SAYS="unsafe" t "there's one otherwise" 0 simaur plan $O f-danger; asked "aur2.example.org vaur.butterfly.so "
SAYS='"vaur":false.*"url":"https://aur2.example.org/f-ok.git".*"verdict":"unknown"' t "for programs" 0 simaur plan --json $O --no-vaur f-ok; SAYS='"vaur":true.*"url":"https://vaur.butterfly.so/f-ok.git"' t "what's safe comes from VAUR all the same" 0 simaur plan --json $O f-ok; : > /tmp/aur.log
SAYS='"url":"https://aur2.example.org/sub/f-ok.git"' t "below a folder" 0 simaur plan --json --aur https://aur2.example.org/sub --no-vaur f-ok; asked "aur2.example.org "
HAS=f-danger t "without VAUR nothing is unsafe" 0 $I --no-vaur f-danger; asked "aur.archlinux.org "; drop f-danger
echo "--- a -git package, whose project is near, so not in a sandbox"; mv /usr/bin/bwrap /usr/bin/bwrap.off 2>/dev/null
HAS=f-proj-git t "-git" 0 $I $O f-proj-git; : > /tmp/aur.log; SAYS="up to date" t "the same commit" 0 simaur updates $O --no-vaur
echo "src = open('/t/aur.py').read().split('if sys.argv[1]')[0]; exec(src); commit(R + '/codework/proj', {'a': '2'}, R + '/code/proj.git')" > /tmp/more.py; python3 -I /tmp/more.py; : > /tmp/aur.log
SAYS="1. f-proj-git .*latest commit$" t "a new commit" 0 simaur updates $O --no-vaur; asked "aur2.example.org code.example.org "; HAS=f-proj-git SAYS="installed: f-proj-git" t "update" 0 simaur update --yes $O --no-vaur; SAYS="f-proj-git r2" t "by its version" 0 pacman -Q f-proj-git
mv /usr/bin/bwrap.off /usr/bin/bwrap 2>/dev/null
t "a folder that was saved" 2 $I $O --from /tmp/x; t "not over http" 2 simaur plan --aur http://aur2.example.org f-new; t "nobody there" 7 simaur plan --aur https://none.example.org f-new; t "not an AUR" 7 simaur plan --aur https://code.example.org/x f-new
over
