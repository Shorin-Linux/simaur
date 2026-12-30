# What other programs do with it, and how it becomes root or somebody else.
. /t/lib.sh; start "jq bubblewrap"; AS="bash /t/as_u.sh"; R="bash /t/review.sh"
quiet() { for i in $(seq 40); do [ -n "$(state)" ] || break; sleep .5; done; }
echo "--- from bash"
HAS="f-dep f-lib f-split" NOT="f-tool tree" SAYS="f-dep 1-1 new: f-dep asked" SHOW=1 t "plan, review, install" 0 $R f-dep f-split
SAYS="refused: missing no-such-thing" t "doesn't exist" 1 $R no-such-thing; SAYS="f-danger 1-1 unsafe" t "unsafe" 5 $R f-danger
python3 -I - <<'P'
open('/tmp/r.py', 'w').write(open('/t/recipes.py').read().split('\n')[1] + "\nadd('f-new', p('f-new', ver='2'))\n")
P
chmod 755 /t; echo '#!/bin/sh
exec sudo SIMAUR_BOX=1 python3 -I /t/aur.py setup /tmp/r.py' > /usr/local/bin/moves-on; chmod 755 /usr/local/bin/moves-on
MEANWHILE=moves-on t "the AUR moves on meanwhile" 0 env MEANWHILE=moves-on $R f-new; pacman -Q f-new; drop f-new
for how in 'echo "touch /tmp/evil-ran" >> $d/b/f-new/PKGBUILD' 'echo x > $d/b/f-new/more' 'rm $d/b/f-new/PKGBUILD; ln -s /etc/passwd $d/b/f-new/PKGBUILD' 'sed -i s/f-new/f-fail/ $d/b/plan.json' 'chmod +x $d/b/f-new/PKGBUILD' 'echo > $d/b/plan.json' 'rm -r $d/b/f-new' 'rm $d/b/f-new/PKGBUILD; mkfifo $d/b/f-new/PKGBUILD' 'plan=${plan/\"id\":\"?/\"id\":\"x}'; do NOT="f-new f-fail" t "changed: $how" 12 env MEANWHILE="$how" timeout 30 $R f-new; done
MEANWHILE= HAS=f-new t "installed by somebody meanwhile" 0 env MEANWHILE="simaur install --yes f-new > /dev/null 2>&1" $R f-new; drop f-new
as_u bash -c 'cd; simaur fetch f-new r; ls -lR r; simaur fetch f-new r; echo "again: $?"; simaur plan --json f-new | jq -c .; simaur updates --json | jq -c .; simaur plan --json no-such; echo "code $?"' 2>&1
echo "--- to root"
t "a program of its own" 0 simaur install --yes --sudo "sudo -n" f-new; drop f-new
printf '#!/bin/sh\nexec sudo "$@"\n' > /usr/local/bin/my-doas; chmod 755 /usr/local/bin/my-doas; HAS=f-new t "another program" 0 simaur install --yes --sudo my-doas f-new; drop f-new
NOT=f-new t "one that isn't there" 9 simaur install --yes --sudo no-such-program f-new; NOT=f-new t "one that does nothing" 9 simaur install --yes --sudo true f-new; NOT=f-new t "one that says something else" 9 simaur install --yes --sudo "echo hello" f-new
AS=; HAS=f-new t "as root, for a user" 0 simaur install --yes --user u f-new; ls -A /home/u/.cache/simaur /var/cache/simaur 2>&1; drop f-new
t "as root, for root" 2 simaur install --yes --user root f-new; t "as root, for nobody known" 2 simaur install --yes --user nosuchuser f-new; AS="bash /t/as_u.sh"; t "a user, for another" 2 simaur install --yes --user n f-new; 
AS="env -i PATH=/usr/bin"; HAS=f-new t "as root with nothing around it" 0 simaur install --yes f-new; drop f-new
AS="bash /t/as_u.sh"; rm -rf /home/u/.cache/simaur; install -d -m755 /opt/elsewhere; ln -s /opt/elsewhere /home/u/.cache/simaur; HAS= t "cache folder that leads elsewhere" 1 simaur install --yes f-new; ls -A /opt/elsewhere; rm -f /home/u/.cache/simaur
pacman -Rdd --noconfirm bubblewrap > /dev/null 2>&1; NOT=f-new t "wants a sandbox" 14 simaur install --yes --sandbox f-new; SAYS="no sandbox" HAS=f-new t "does without" 0 simaur install --yes f-new; drop f-new
echo "--- a program in Rust"
python3 -I - <<'P'
open('/tmp/r.py', 'w').write(open('/t/recipes.py').read().split('\n')[1] + "\nadd('downgrade', p('downgrade', more='depends=(f-lib tree)'))\n"); 
P
python3 -I /t/aur.py setup /tmp/r.py; HAS="downgrade f-lib tree" t "tiny" 0 /t/in/tiny; pacman -Qe downgrade; pacman -Qd f-lib tree; rm -rf /home/u/.cache/example
echo "--- chroot"
mkdir -p /mnt/r; tar -C / --one-file-system --exclude=./mnt --exclude=./srv --exclude=./var/cache/pacman -cf - . | tar -C /mnt/r -xf -; C=/mnt/r; mkdir -p $C/var/cache/pacman/pkg $C/proc $C/sys $C/dev $C/run $C/tmp; chmod 1777 $C/tmp
into() { chroot $C env -i PATH=/usr/bin HOME=/root LANG=C.UTF-8 TERM=xterm "$@"; }
mount -t proc proc $C/proc; mount --bind /dev $C/dev; mount -t tmpfs none $C/run; cp /etc/resolv.conf $C/etc/ 2>/dev/null
into simaur install --yes f-new f-dep 2>&1 | tail -4; into pacman -Q f-new f-dep; into pacman -Q f-tool; ls -A $C/var/cache/simaur $C/run; cmp /etc/passwd $C/etc/passwd
into pacman -Rns --noconfirm f-new > /dev/null 2>&1; umount $C/dev $C/proc $C/run; mount --bind $C $C; mount -t proc proc $C/proc; mount --bind /dev $C/dev; mount -t tmpfs none $C/run; echo "with a mount point"
into simaur install --yes f-new 2>&1 | tail -4; into pacman -Q f-new; umount $C/dev $C/proc $C/run
echo "without proc"; into pacman -Rns --noconfirm f-new > /dev/null 2>&1; into simaur install --yes f-new 2>&1 | tail -5; into pacman -Q f-new; mount | grep mnt/r
over
