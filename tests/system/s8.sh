# What the recipes of -git packages say about their projects is remembered, and Arch's copy of the AUR says it of many in one go. The projects are near, so nothing is shut in.
. /t/lib.sh; id u > /dev/null 2>&1 || useradd -m u; apart; start ""; echo "127.0.0.1 github.com" >> /etc/hosts;
P=/var/cache/simaur/recipes; [ -z "${USER_:-}" ] || { AS="bash /t/as_u.sh"; P=/home/u/.cache/simaur/recipes; }; own=$(echo m-{0..8}-git);
aur <<'P'
for n in range(9):
    commit(R + f'/codework/m{n}', {'a': '1'}, R + f'/code/m{n}.git')
    add(f'm-{n}-git', p(f'm-{n}-git', more=f"source=('git+https://code.example.org/m{n}.git')\nsha256sums=(SKIP)"), LastModified=1700000000)
P
for x in $own; do fake $x 1.r1.gabcdef0-1; done
# asked <words…>: the check finds all of them, or those, and asks for as many recipes: <all in one go> <one by one>.
asked() { : > /tmp/aur.log; ${AS:-} simaur updates --json ${MORE:-} > /tmp/u.json 2> /tmp/u.err; echo "$(grep -c '^github.com POST.*upload-pack' /tmp/aur.log) $(grep -c '^aur2*[.a-z]* GET /.*git/info/refs' /tmp/aur.log)"; }
all() { of '" ".join(sorted(u["name"] for u in j["updates"])), " ".join(j["unchecked"]), (j["aur_error"] or {}).get("kind")'; }
every="('$own', '', None)"
is "the first time in one go" "$(asked)" "2 0"; is "all are known" "$(all)" "$every"
is "nobody has to be asked again" "$(asked)" "0 0"; is "and they still are" "$(all)" "$every"
aur <<'P'
add('m-3-git', p('m-3-git', ver='2', more="source=('git+https://code.example.org/m3.git')\nsha256sums=(SKIP)"))
P
is "about one with a new version nobody has to be asked" "$(asked)" "0 0"; is "it's there" "$(all)" "$every"
aur <<'P'
add('m-4-git', p('m-4-git', more="source=('git+https://code.example.org/nowhere.git')\nsha256sums=(SKIP)"))
P
is "one that has changed without that comes from the AUR while the copy may be behind" "$(asked)" "0 1"; is "and counts" "$(all)" "('${own/m-4-git /}', 'm-4-git', None)"; is "once" "$(asked)" "0 0"
aur <<'P'
add('m-4-git', p('m-4-git', more="source=('git+https://code.example.org/m4.git')\nsha256sums=(SKIP)"), LastModified=1700000001)
P
is "later from the copy" "$(asked)" "2 0"; is "all are there" "$(all)" "$every"
echo "--- a copy that has something else"
C=/srv/aur/copy/archlinux/aur.git; rm $P; git -C $C update-ref -d refs/heads/m-1-git
is "one is missing there" "$(asked)" "4 1"; is "all are known" "$(all)" "$every"
rm $P; aur <<'P'
sh(['git', '-C', COPY, 'update-ref', 'refs/heads/m-2-git', 'refs/heads/m-0-git'], env=GIT); add('m-1-git', p('m-1-git', more="source=('git+https://code.example.org/m1.git')\nsha256sums=(SKIP)"), LastModified=1700000000); info['m-5-git']['Version'] = '1.r1.gabcdef0-1'
P
is "one is another there, and one has another version" "$(asked)" "2 2"; is "all are known" "$(all)" "$every"; is "that's remembered too" "$(asked)" "0 0"
rm $P; mv $C $C.off; is "there's none" "$(asked)" "0 8"; is "all are known" "$(all)" "$every"; mv $C.off $C
rm $P; MORE="--aur https://aur2.example.org"; is "another AUR has none" "$(asked | cut -d' ' -f1)" 0; is "all are known" "$(all)" "$every"
MORE=; is "what that one says isn't taken for this one's" "$(asked)" "2 2"; is "all are known" "$(all)" "$every"; is "this one's stays" "$(asked)" "0 0"; MORE="--aur https://aur2.example.org"; is "and that one's" "$(asked)" "0 0"; MORE=
echo "--- a branch that speaks for another"
aur <<'P'
info['m-5-git']['Version'] = '1-1'; add('m-2-git', p('m-2-git', more="source=('git+https://code.example.org/m2.git')\nsha256sums=(SKIP)"), LastModified=1700000000)
commit(R + '/work/evil', {'PKGBUILD': 'x', '.SRCINFO': "pkgbase = m-1-git\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\tsource = git+https://code.example.org/nowhere.git\n\npkgname = m-1-git\n"}, R + '/evil.git')
sh(['git', '-C', COPY, 'fetch', '-q', R + '/evil.git', '+HEAD:refs/heads/m-0-git'], env=GIT)
P
rm $P; is "it isn't believed" "$(asked)" "2 1"; is "all are known" "$(all)" "$every"; is "nothing of it is remembered" "$(grep -c nowhere $P)" 0
aur <<'P'
sh(['git', '-C', COPY, 'fetch', '-q', R + '/git/m-0-git.git', '+HEAD:refs/heads/m-0-git'], env=GIT)
P
aur <<'P'
add('m-6-git', p('m-6-git', more="source=('git+https://code.example.org/m6.git')\nsha256sums=(SKIP)"), srcinfo="pkgbase = m-6-git\n\tpkgdesc = " + "x" * 300000 + "\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\tsource = git+https://code.example.org/m6.git\n\npkgname = m-6-git\n", LastModified=1700000000)
P
rm $P; is "one says too much to be read from the copy" "$(asked)" "2 1"; is "all are known" "$(all)" "$every"
aur <<'P'
add('m-6-git', p('m-6-git', more="source=('git+https://code.example.org/m6.git')\nsha256sums=(SKIP)"), LastModified=1700000000)
P
echo "--- an AUR that has enough"
rm $P; mv $C $C.off; echo "429 .*" > /tmp/git-bad; asked > /tmp/n; is "it isn't asked for all of them" "$(($(cut -d' ' -f2 < /tmp/n) <= 4))" 1; is "that's said" "$(all)" "('m-3-git', '${own/m-3-git /}', 'busy')"
SAYS="aur.archlinux.org refused" t "in words too" 0 simaur updates
echo "429 m-[5-8]-git" > /tmp/git-bad; asked > /tmp/n; is "what it said until then counts" "$(of 'j["aur_error"], len(j["updates"]) >= 4')" "({'kind': 'busy', 'names': ['aur.archlinux.org']}, True)"; echo "502 m-8-git" > /tmp/git-bad; asked > /dev/null; is "only one is missing" "$(all)" "('${own/ m-8-git}', 'm-8-git', None)"; rm /tmp/git-bad; is "and the next time only the rest is asked for" "$(asked)" "0 1"; is "all are known" "$(all)" "$every"
sed -i '/m-[0-3]-git/!d' $P; touch /tmp/git-hangs; is "its repositories say nothing" "$(took 9 31)" "0 in time"; is "what's known counts all the same" "$(all)" "('$(echo m-{0..3}-git)', '$(echo m-{4..8}-git)', None)"; rm /tmp/git-hangs; mv $C.off $C
echo "--- a file that isn't in order"
{ head -3 $P; echo '{"base":"m-5-git","version":'; head -c 3000 /dev/urandom; echo; } > /tmp/p; cp /tmp/p $P; is "what's left of it counts" "$(asked)" "2 0"; is "all are known" "$(all)" "$every"; is "and it's in order again" "$(asked)" "0 0"
head -c 5000000 /dev/zero > $P; is "far too large" "$(asked)" "2 0"; is "nor does it stay so" "$(($(stat -c %s $P) < 5000))" 1
rm $P; mkdir $P; asked > /dev/null; is "it can't be written" "$(all)" "$every"; is "nothing is left of that" "$(ls ${P%/*} | xargs)" recipes; rmdir $P
: > /tmp/precious; ln -s /tmp/precious $P; asked > /dev/null; is "a link in its place" "$(all) $(stat -c %s /tmp/precious) $(stat -c %F $P)" "$every 0 regular file"; rm $P
for x in 1 2 3; do ${AS:-} simaur updates --json > /tmp/u$x.json 2>&1 & w+=" $!"; done; wait $w; cp /tmp/u2.json /tmp/u.json; is "several at once" "$(all)" "$every"; is "and it's in order" "$(asked)" "0 0"
over
