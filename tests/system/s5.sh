# What another program gets: one line of JSON, whatever happens, and all the words elsewhere.
. /t/lib.sh; apart; start "$WITH"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
own o-dep 1-1 0; own o-one 1-1 0; own o-build 1-1 0; own o-other 1-1 0
# j <name> <code> <what it has to be> <command…>: "what" is Python with j, the JSON, and names(k), those in one of its lists.
j() { local name=$1 want=$2 what=$3 c; shift 3; ${AS:-} "$@" > /tmp/out 2> /tmp/err < /dev/null; c=$?; what=$what python3 -I - > /tmp/said <<'P' || c="$c, $(tail -n 3 /tmp/said)"
import json, os, sys
s = open('/tmp/out').read(); sys.stderr = sys.stdout
if s.count('\n') != 1 or s[-1] != '\n': sys.exit('not one line: ' + s[:300])
j = json.loads(s); names = lambda k: ' '.join(sorted(n if isinstance(n, str) else n['name'] for n in j[k])); why = lambda k: {n['name']: (n['error']['kind'], *n['error']['names'], *([n['error']['why']] if 'why' in n['error'] else [])) for n in j[k]}
e = j.get('error'); e = e and (e['kind'], *e['names'])
if not eval(os.environ['what']): sys.exit('it is ' + s)
P
  check "$name" "$want" "$c" "$(cat /tmp/err)"; }
aur <<'P'
for n in ('z-one', 'z-was', 'z-is'): add(n, p(n, more={'z-one': 'depends=(o-dep)\nmakedepends=(o-build)', 'z-is': 'conflicts=(z-was)'}.get(n, '')))
add('z-bad', p('z-bad', build='return 1')); add('z-on', p('z-on', more='depends=(z-bad)')); add('z-lie', "pkgname=z-lie\npkgver=1\npkgrel=1\narch=(any)\nlicense=(MIT)\npackage() { depends=(o-other); }\n", srcinfo="pkgbase = z-lie\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\npkgname = z-lie\n")
P
I="simaur install --json --yes"; ALL="format installed current unchecked marked removed left failed log error"
echo "--- install"
HAS="z-one o-one" j "what's there now, and what for" 0 "' '.join(j) == '$ALL' and sorted((i['name'], i['version'], i['for'], i.get('verdict')) for i in j['installed']) == [('o-dep', '1-1', 'needed', None), ('o-one', '1-1', 'asked', None), ('z-one', '1-1', 'asked', 'new')] and not j['left'] and not j['failed'] and j['error'] is None and j['log'] is None" $I z-one o-one
is "all the rest is said elsewhere" "$(grep -o "=== Plan\|Finished making\|^installing o-one" /tmp/err | sort | xargs)" "=== Plan Finished making installing o-one"
j "and once more" 0 "not j['installed'] and names('current') == 'o-one z-one' and e is None" $I z-one o-one; pacman -D --asdeps o-one > /dev/null; j "marked" 0 "names('marked') == 'o-one' and names('current') == 'o-one z-one'" $I z-one o-one
HAS=o-other j "some of it can't be" 8 "names('installed') == 'o-other' and why('failed') == {'z-bad': ('build', 'z-bad', 'failed'), 'z-on': ('build', 'z-on', 'z-bad', 'needs')} and e == ('build', 'z-bad')" $I z-on z-bad o-other; drop o-other
j "it can't be installed" 6 "why('failed') == {'z-lie': ('needs', 'o-other', 'z-lie')} and e == ('needs', 'o-other', 'z-lie')" $I z-lie
HAS=z-was j "some of it was left out" 4 "names('installed') == 'z-was' and why('left') == {'z-none': ('missing', 'z-none')} and e == ('missing', 'z-none') and not j['failed']" $I -k z-was z-none
j "one that would remove something" 16 "e == ('removes', 'z-is', 'z-was') and not j['installed']" $I z-is; HAS=z-is NOT=z-was j "and did" 0 "names('removed') == 'z-was' and names('installed') == 'z-is'" $I --replace z-is
echo "--- what was there is gone"
rm -rf /tmp/plan; ${AS:-} simaur fetch o-one /tmp/plan > /dev/null; drop o-one; NOT=o-one NEVER="up to date" j "nothing says that it's there" 12 "e == ('changed',) and not j['current']" $I --from /tmp/plan
rm -rf /tmp/plan; pacman -S --noconfirm o-one > /dev/null 2>&1; ${AS:-} simaur fetch o-one o-other /tmp/plan > /dev/null; drop o-one; NOT="o-one o-other" j "neither together with others" 12 "e == ('changed',)" $I --from /tmp/plan
rm -rf /tmp/plan; pacman -S --noconfirm o-one > /dev/null 2>&1
echo "--- update"
aur <<'P'
add('z-one', p('z-one', ver='2', more='depends=(o-dep)')); add('z-is', p('z-is', ver='2', build='return 1'))
P
j "one is new, one isn't" 8 "[(i['name'], i['version'], i['for']) for i in j['installed']] == [('z-one', '2-1', 'asked')] and why('failed') == {'z-is': ('build', 'z-is', 'failed')}" simaur update --json --yes
aur <<'P'
add('z-is', p('z-is'))
P
j "nothing to do" 0 "not j['installed'] and e is None" simaur update --json --yes
echo "--- why nothing is done"; drop z-is
rm -rf /tmp/plan; ${AS:-} simaur fetch --json z-was > /dev/null 2>&1; j "a usage that makes no sense" 2 "e[0] == 'usage' and len(e) == 2" simaur install --json; j "for a plan too" 2 "e[0] == 'usage'" simaur plan --json --what z-one; j "one that's only seen later" 2 "e[0] == 'usage'" $I --makepkg-conf /none z-was
j "nobody can be asked" 3 "e == ('refused',)" simaur install --json z-was; j "no such package" 4 "e == ('missing', 'z-none')" $I z-none; j "neither for a plan" 4 "list(j) == ['format', 'error'] and e == ('missing', 'z-none')" simaur plan --json z-none
KEEPS=log; HAS=z-was j "with a log" 0 "os.path.getsize(j['log']) > 100" $I -q z-was; is "nothing of it is said" "$(grep -c "Finished making" /tmp/err)" 0; drop z-was
touch /tmp/net-off; j "no network" 7 "e == ('offline',)" $I z-was; rm /tmp/net-off
printf '#!/bin/sh\necho "nobody may do that" >&2\nexit 1\n' > /usr/local/bin/no-sudo; chmod +x /usr/local/bin/no-sudo
id u > /dev/null 2>&1 || useradd -m u; cp /etc/passwd /tmp/passwd; AS="bash /t/as_u.sh"; rm -rf /var/cache/simaur/log; SAYS="log: /home/u/.cache/simaur/log/" j "why nobody became root is in the log" 9 "e == ('root',) and open(j['log']).read() == 'nobody may do that\n'" $I -q --sudo /usr/local/bin/no-sudo z-was; NEVER="log:" j "without one it's said at once" 9 "e == ('root',) and j['log'] is None" $I --sudo /usr/local/bin/no-sudo z-was; is "at once" "$(grep -c "nobody may do that" /tmp/err)" 1
over
