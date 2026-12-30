. /t/lib.sh; start "$WITH"; A="python3 -I /t/at.py -t 60"
[ -z "${USER_:-}" ] || AS="bash /t/as_u.sh"
rm -f /var/cache/pacman/pkg/o-*; mkdir -p /srv/own; python3 -I /t/repo.py make /srv/own o-large 1-1 40; python3 -I /t/repo.py make /srv/own o-slow 1-1 0 'post_install() { for i in 1 2 3 4 5 6; do echo step $i; sleep 1; done; }'
python3 -I /t/repo.py make /srv/own o-tool 1-1 0; setsid python3 -I /t/repo.py serve /srv/own 8089 > /dev/null 2>&1 &
sleep .5; I="simaur install --yes"
quiet() { for i in $(seq 40); do [ -n "$(state)" ] || break; sleep .5; done; }
echo "--- cancelled"
SAYS="code 130" t "^C when asked" 0 $A "[Y/n]=^C" -- simaur install f-ok
echo 4 > /tmp/net-slow; t "^C while it plans" 130 timeout --preserve-status -s INT 2 simaur plan f-dep; rm /tmp/net-slow
echo 2000000 > /tmp/rate; NOT=o-large SAYS="code 130" t "^C while pacman downloads" 0 $A "Retrieving=@SLEEP2,^C" -- $I o-large; ls -la /var/cache/pacman/pkg | grep "o-large"; find /var/cache/pacman/pkg -type d -name "download-*" ! -empty; rm -f /var/cache/pacman/pkg/o-large*
NOT="f-slow tree" SAYS="code 130" t "^C while it builds" 0 $A "building now=@SLEEP1,^C" -- $I f-slow
HAS=o-slow NOT=f-ok SAYS="step 6" t "^C while pacman installs" 0 $A "step 2=^C" -- $I o-slow f-ok; pacman -Q o-slow; drop o-slow
t "stopped while it builds" 130 timeout --preserve-status 6 $I f-slow
echo "--- killed"
out=$(${AS:-} $A "building now=@SLEEP1,@KILL" -- $I f-slow 2>&1); quiet; if [ -n "${USER_:-}" ]; then ls -A /home/u/.cache/simaur; KEEPS=room- NOT="f-slow" check "killed while it builds, as a user" 0 0 "$out"; t "the next one removes the folder" 0 simaur plan f-ok; else NOT="f-slow" check "killed while it builds" 0 0 "$out"; fi
out=$(${AS:-} $A "building now=@SLEEP1,@HUP" -- $I f-slow 2>&1); quiet; NOT="f-slow" check "terminal closed while it builds" 0 0 "$out"
out=$(${AS:-} $A "step 2=@KILL" -- $I o-slow 2>&1); quiet; HAS=o-slow check "killed while pacman installs" 0 0 "$out"; grep -c "step 6" <<< "$out"; pacman -Qk o-slow; drop o-slow
out=$(${AS:-} $A "step 2=@HUP" -- $I o-slow 2>&1); quiet; HAS=o-slow check "terminal closed while pacman installs" 0 0 "$out"; pacman -Qk o-slow; drop o-slow
out=$(${AS:-} $A "Retrieving=@SLEEP1,@KILL" -- $I o-large 2>&1); quiet; NOT=o-large check "killed while pacman downloads" 0 0 "$out"; ls -la /var/cache/pacman/pkg | grep "o-large"; find /var/cache/pacman/pkg -type d -name "download-*" ! -empty; rm -f /var/cache/pacman/pkg/o-large*
echo 8000000 > /tmp/rate; HAS=o-large t "after that" 0 $I o-large; drop o-large; rm -f /var/cache/pacman/pkg/o-large*
echo "--- damaged"; cp /srv/own/o-tool* /var/cache/pacman/pkg/; echo x >> /var/cache/pacman/pkg/o-tool-1-1-any.pkg.tar.zst; HAS=o-tool t "a damaged file in the cache" 0 $I o-tool
echo "--- network"
touch /tmp/net-off; t "gone while it plans" 7 $I f-ok; rm /tmp/net-off
touch /tmp/vaur-off; SAYS="VAUR's rating unavailable" HAS=f-ok t "VAUR gone" 0 $I f-ok; drop f-ok; rm /tmp/vaur-off
echo 503 > /tmp/aur-bad; SAYS="aur.archlinux.org" t "AUR out of order" 7 $I f-new; rm /tmp/aur-bad
echo 1000000 > /tmp/rate; (sleep 5; touch /tmp/net-off) & NOT=o-large t "gone while pacman downloads" 7 $I o-large; rm -f /tmp/net-off; echo 90000000 > /tmp/rate
over
