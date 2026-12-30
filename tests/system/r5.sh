# Several that provide what's needed. WITH=bubblewrap or not.
. /t/lib.sh; start "$WITH"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"; I="simaur install --yes"
j() { ${AS:-} simaur plan --json "$@" 2>/dev/null | python3 -I -c 'import json,sys; j=json.load(sys.stdin); print(*[f"{c[chr(110)+"eed"]} by {c["by"]}: " + " ".join(f"{o["repo"]}/{o["name"]}" for o in c["from"]) for c in j["choices"]], sep="; ")'; }
is() { n=$((n + 1)); if [ "$2" = "$3" ]; then echo "ok    $1"; else bad=$((bad + 1)); echo "WRONG $1: $2 for $3"; fi; }
why() { pacman -Qi "$1" 2>/dev/null | sed -n 's/^Install Reason *: //p' | grep -q "$2" || { bad=$((bad + 1)); echo "WRONG $1 isn't $2"; }; }
cat > /tmp/v.py <<'P'
exec(open('/t/recipes.py').read().split('\n')[1])
add('v-app', p('v-app', more='depends=(v-thing)')); add('v-late', p('v-late', more='depends=("v-thing>=2")'))
for n, v, w in (('v-one', 1, 5), ('v-two', 2, 50), ('v-three', 3, 7)): add(n, p(n, more=f'provides=(v-thing={v})\nconflicts=(v-thing)'), votes=w)
add('v-cron', p('v-cron', more='depends=(cron)')); add('v-build', p('v-build', more='makedepends=(cron)')); add('v-java', p('v-java', more='depends=("java-runtime>=17")'))
P
python3 -I /t/aur.py setup /tmp/v.py; drop cronie fcron
echo "--- AUR"
is "by votes" "$(j v-app)" "v-thing by v-app: aur/v-two aur/v-three aur/v-one"; is "only those that are new enough" "$(j v-late)" "v-thing>=2 by v-late: aur/v-two aur/v-three"
is "the one that's preferred first" "$(j --prefer v-one v-app)" "v-thing by v-app: aur/v-one aur/v-two aur/v-three"; is "one that won't do" "$(j --prefer v-one v-late)" "v-thing>=2 by v-late: aur/v-two aur/v-three"
SAYS="v-thing is provided by v-two, other packages that provide it: v-three v-one" t "it says so" 0 simaur plan v-app
HAS="v-app v-one" NOT="v-two" t "installs that one" 0 $I --prefer v-one v-app; why v-one "Installed as"; is "nothing to choose any more" "$(j v-app)" ""; drop v-app v-one
is "asked for by name" "$(j v-three v-app)" ""; is "a name that's of no use" "$(j --prefer nothing --prefer fcron v-app)" "v-thing by v-app: aur/v-two aur/v-three aur/v-one"
echo "--- repositories"
is "in pacman's order" "$(j v-cron)" "cron by v-cron: extra/cronie extra/fcron"; is "with a version" "$(j v-java | cut -c1-65)" "java-runtime>=17 by v-java: extra/jdk-openjdk extra/jdk17-openjdk"
HAS="v-cron fcron" NOT=cronie t "installs that one" 0 $I --prefer fcron v-cron; why fcron "Installed as"; is "nothing to choose any more" "$(j v-build)" ""; drop v-cron fcron
HAS="v-cron cronie" NOT=fcron t "pacman's own first one" 0 $I v-cron; drop v-cron cronie
HAS=v-build NOT="cronie fcron" SAYS="removed build dependencies:.*fcron" t "only for building" 0 $I --prefer fcron v-build; drop v-build
HAS=fcron NOT=cronie t "what was asked for is only provided" 0 $I --prefer fcron cron; why fcron Explicit; drop fcron
is "asked for as well" "$(j fcron v-cron)" ""; is "what was asked for is only provided" "$(j cron)" "cron by : extra/cronie extra/fcron"
cp /etc/passwd /tmp/passwd; echo "--- saved"
rm -rf /tmp/p; ${AS:-} simaur fetch --prefer fcron --prefer v-three v-app v-cron f-new /tmp/p > /dev/null 2>&1; HAS="v-three fcron f-new" NOT="v-two cronie" t "from a folder" 0 $I --from /tmp/p
over
