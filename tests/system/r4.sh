# The history of recipes, for whoever looks through them. WITH=bubblewrap or not.
. /t/lib.sh; start "$WITH"; I="simaur install --yes"
q() { python3 -I -c 'import json,sys; j=json.load(open("/tmp/h.json")); print(eval(sys.argv[1]))' "$1"; }
is() { n=$((n + 1)); local s; s=$(q "$2"); if [ "$s" = "$3" ]; then echo "ok    $1"; else bad=$((bad + 1)); echo "WRONG $1: $s for $3"; fi; }
cat > /tmp/h1.py <<'P'
exec(open('/t/recipes.py').read().split('\n')[1])
for v in '123': add('h-a', p('h-a', ver=v, build='echo ' + v)); add('h-safe', p('h-safe', ver=v), status='safe')
P
python3 -I /t/aur.py setup /tmp/h1.py; $I h-a h-safe > /dev/null 2>&1; pacman -Q h-a h-safe
sed -i "s/in '123'/in '45'/" /tmp/h1.py; echo "info['h-a']['Maintainer'] = 'x\"<b>'; add('h-new', p('h-new')); commit(R + '/work/h-a', {'PKGBUILD': 'pkgname=h-a; $(printf 'x%.0s' {1..60000})\n'}, R + '/git/h-a.git')" >> /tmp/h1.py; python3 -I /t/aur.py setup /tmp/h1.py
: > /tmp/aur.log; simaur plan --json h-a > /tmp/h.json; is "not without being asked" '"history" in j["aur"][0] or "about" in j["aur"][0]' False
rm -rf /tmp/d; simaur fetch --json --history h-a h-safe h-new /tmp/d > /tmp/h.json; H='j["aur"][0]["history"]'
is "how many there are, the last one first" "($H['count'], len($H['changes']), $H['changes'][0]['id'] == j['aur'][0]['commit'], $H['changes'][0]['mail'])" "(6, 6, True, 'x@example.org')"
is "the last three" "($H['recent'].count('\\ncommit '), len($H['recent'].encode()) <= 48 << 10)" "(0, True)"
is "since what's installed" "($H['since']['version'], $H['since']['sure'], '+pkgver=4' in $H['since']['diff'] or 'pkgver = 5' in $H['since']['diff'], $H['since']['cut'])" "('3-1', True, True, True)"
is "what the AUR says" '(j["aur"][0]["about"]["Maintainer"], j["aur"][0]["about"]["NumVotes"], j["aur"][1]["about"]["Name"])' "('x\"<b>', 1, 'h-safe')"
is "from VAUR" '("vaur" in j["aur"][1]["url"], j["aur"][1]["history"]["count"], j["aur"][1]["history"]["since"]["version"])' "(True, 5, '3-1')"
is "never installed" '(j["aur"][2]["history"]["count"], j["aur"][2]["history"]["since"])' "(1, None)"
id=$(q 'j["id"]'); python3 -I -c 'import json; j=json.load(open("/tmp/d/plan.json")); print("saved with it" if "history" in json.dumps(j) else "saved without it")'
simaur plan --json h-a h-safe h-new > /tmp/h.json; is "the same id without" 'j["id"]' "$id"
NOT= HAS="h-new" t "and it's installed" 8 $I --from /tmp/d --id "$id"; pacman -Q h-a h-safe h-new
t "only for programs" 2 simaur plan --history h-a; t "not for updates" 2 simaur updates --json --history
over
