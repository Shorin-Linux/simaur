# Two of them at once, and pacman beside them: what was only there for building.
. /t/lib.sh; apart; start "$WITH"; I="simaur install --yes"; [ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
own o-tool 1-1 0; own o-lib 1-1 0; why() { pacman -Qi "$1" 2>/dev/null | sed -n 's/^Install Reason *: //p'; }
# While another one runs there's always something left.
t2() { state() { :; }; t "$@"; unset -f state; eval "$STATE"; }; STATE=$(declare -f state)
until_there() { for i in $(seq 200); do pacman -Q "$1" > /dev/null 2>&1 && return; sleep .1; done; }
aur <<'P'
for n in ('z-slow', 'z-late', 'z-more', 'z-none'): add(n, p(n, more='makedepends=(o-tool o-lib)', build='sleep 6' + ('; return 1' if n == 'z-none' else '')))
P
echo "--- one that somebody builds with is wanted for something else"
rm -rf /tmp/plan; t "fetch" 0 simaur fetch --asdeps o-lib /tmp/plan
$AS $I z-slow > /tmp/first 2>&1 < /dev/null & A=$!; until_there o-lib; sleep .5;
SAYS="kept as dependencies: o-tool" t2 "it's to stay" 0 $I --asdeps o-tool; SAYS="up to date: o-tool" t2 "it's said once" 0 $I --asdeps o-tool; t2 "by a plan from before" 0 $I --from /tmp/plan; wait $A; is "the first one is fine" $? 0
is "they're there, for others" "$(why o-tool), $(why o-lib)" "Installed as a dependency for another package, Installed as a dependency for another package"; HAS="z-slow o-tool o-lib" t "nothing is left" 0 true; drop o-tool o-lib
NOT="o-tool o-lib" HAS=z-late t "otherwise they go" 0 $I z-late
$AS $I z-more > /tmp/first 2>&1 < /dev/null & A=$!; until_there o-lib; sleep .5; SAYS="marked as explicitly installed: o-tool" t2 "the user's own" 0 $I o-tool; wait $A; is "it's there" "$(why o-tool)" "Explicitly installed"; NOT=o-lib t "the other one isn't" 0 true; drop o-tool
echo "--- somebody else installs it while it's to go"
$AS $I z-none > /tmp/first 2>&1 < /dev/null & A=$!; until_there o-lib; sleep .5; mkdir -p /etc/pacman.d/hooks
printf '[Trigger]\nOperation = Install\nOperation = Upgrade\nType = Package\nTarget = o-tool\n\n[Action]\nWhen = PreTransaction\nExec = /usr/bin/sleep 10\n' > /etc/pacman.d/hooks/slow.hook
pacman -S --noconfirm --asexplicit o-tool > /dev/null 2>&1; echo "pacman is done: $?"; wait $A; is "the build failed" $? 8; rm /etc/pacman.d/hooks/slow.hook
HAS=o-tool NOT="o-lib z-none" t "what's the user's by then stays" 0 true; is "it's the user's" "$(why o-tool)" "Explicitly installed"
over
