//! Other programs, and folders to work in: whatever happens, neither stays behind.

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The user's way to the network, and all of their surroundings that other programs get.
const KEPT: [&str; 8] = ["http_proxy", "https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY", "no_proxy", "NO_PROXY", "TZ"];
/// How often it's looked whether it's to end, in milliseconds, and how long a program has for that once it was asked to.
const LOOK: i32 = 100;
const LATE: Duration = Duration::from_secs(5);

/// One of the system's own programs. It ends with the thread that starts it.
pub fn command(p: &str) -> Command { let mut c = bare(p); die_with_us(&mut c); c }
/// The same without an end.
pub fn bare(p: &str) -> Command {
    let mut c = Command::new(p);
    c.env_clear().envs([("PATH", "/usr/bin"), ("HOME", "/"), ("LC_ALL", "C")]).stdin(Stdio::null());
    for k in KEPT { if let Some(v) = std::env::var_os(k) { c.env(k, v); } }
    c
}
fn die_with_us(c: &mut Command) {
    let us = std::process::id();
    // SAFETY: only system calls, which is all that's allowed between fork and exec.
    unsafe {
        c.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 { return Err(io::Error::last_os_error()); }
            // Already gone, before the kernel was told.
            if std::os::unix::process::parent_id() != us { return Err(io::ErrorKind::Interrupted.into()); }
            Ok(())
        });
    }
}

/// For what a stranger wrote and isn't shut in: a process of its own watches it, and ends all that's left of it once it's over, once it's told to with SIGTERM, or once this program is gone. Nobody in there gets more rights than they have, so a password that sudo still remembers is of no use to it.
pub fn watched(p: &str) -> Command {
    let mut c = bare(p);
    let us = std::process::id();
    // SAFETY: nothing but system calls between fork and exec. The one that watches never comes back from here.
    unsafe {
        c.pre_exec(move || {
            let well = |r: i32| if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) };
            // Started as root, it could still become that again. A child that runs another program can't.
            let (user, group) = (libc::geteuid(), libc::getegid());
            well(libc::setresgid(group, group, group))?;
            well(libc::setresuid(user, user, user))?;
            well(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))?;
            well(libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1))?;
            let (mut wait, mut before): (libc::sigset_t, libc::sigset_t) = (std::mem::zeroed(), std::mem::zeroed());
            libc::sigemptyset(&mut wait);
            for s in [libc::SIGTERM, libc::SIGCHLD, libc::SIGINT] { libc::sigaddset(&mut wait, s); }
            libc::sigprocmask(libc::SIG_BLOCK, &wait, &mut before);
            let child = well(libc::fork())?;
            if child == 0 {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                // The user's terminal is out of reach from another session, so nobody can ask them there for a password or type something for them.
                libc::setsid();
                libc::sigprocmask(libc::SIG_SETMASK, &before, std::ptr::null_mut());
                return Ok(());
            }
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            // Whoever started it waits for the last one that has this.
            libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32);
            let mut end = 1;
            while std::os::unix::process::parent_id() == us {
                let (mut s, mut over) = (0, false);
                loop {
                    let p = libc::waitpid(-1, &mut s, libc::WNOHANG);
                    if p <= 0 { break; }
                    if p == child { over = true; end = if libc::WIFEXITED(s) { libc::WEXITSTATUS(s) } else { 1 }; }
                }
                if over || libc::sigwaitinfo(&wait, std::ptr::null_mut()) == libc::SIGTERM { break; }
            }
            // Whoever loses their parent becomes a child of this one.
            for _ in 0..500 {
                loop { match libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) { 0 => break, p if p < 0 => libc::_exit(end), _ => {} } }
                let f = libc::open(c"/proc/thread-self/children".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
                let mut b = [0u8; 4096];
                let n = libc::read(f, b.as_mut_ptr().cast(), b.len());
                libc::close(f);
                let mut pid = 0;
                for b in &b[..n.max(0) as usize] { if b.is_ascii_digit() { pid = pid * 10 + i32::from(b - b'0'); } else { if pid > 1 { libc::kill(pid, libc::SIGKILL); } pid = 0; } }
                libc::usleep(10_000);
            }
            libc::_exit(end)
        });
    }
    c
}

/// Runs it to its end, until it's to stop or for so long, with `out` for what it says. `err` if that includes its errors. Whether it went well.
pub fn run(c: &mut Command, stop: &AtomicBool, time: Option<Duration>, err: bool, out: &mut dyn FnMut(&[u8])) -> io::Result<bool> {
    let (from, to) = io::pipe()?;
    c.stderr(if err { to.try_clone()?.into() } else { Stdio::null() }).stdout(to);
    let child = c.spawn();
    // The command keeps its ends for another time.
    c.stdout(Stdio::null()).stderr(Stdio::null());
    let begun = Instant::now();
    attend(&mut child?, from, &mut || stop.load(Relaxed) || time.is_some_and(|t| begun.elapsed() > t), (libc::SIGTERM, LATE), out)
}
/// Listens to it until its end. As long as it says nothing, `out` gets just that every now and then. Once it's to stop it gets that signal, and is killed if it hasn't ended so long after that. Whether it went well.
pub fn attend(child: &mut Child, mut from: io::PipeReader, stop: &mut dyn FnMut() -> bool, (signal, late): (i32, Duration), out: &mut dyn FnMut(&[u8])) -> io::Result<bool> {
    let (mut asked, mut over, mut b): (Option<Instant>, _, _) = (None, false, vec![0u8; 16 << 10]);
    // Whether something came within that time, its end included.
    let mut hear = |over: &mut bool, time: i32, out: &mut dyn FnMut(&[u8])| {
        let mut f = libc::pollfd { fd: if *over { -1 } else { from.as_raw_fd() }, events: libc::POLLIN, revents: 0 };
        // SAFETY: a descriptor of ours, or none.
        let n = unsafe { libc::poll(&mut f, 1, time) };
        if n > 0 { match from.read(&mut b) { Ok(n) if n > 0 => out(&b[..n]), Err(e) if e.kind() == io::ErrorKind::Interrupted => {} _ => *over = true } }
        n
    };
    let end = loop {
        let time = if over { 10 } else { LOOK };
        let n = hear(&mut over, time, out);
        if n == 0 { out(&[]); }
        // Whoever else may still have the other end has nothing to say any more. What it said last may have come just now, and that's no more than fits in there.
        if n <= 0 && let Some(s) = child.try_wait()? { for _ in 0..64 { if over || hear(&mut over, 0, out) <= 0 { break; } } break s; }
        if asked.is_none() && stop() {
            asked = Some(Instant::now());
            // SAFETY: a child of ours that nobody has waited for yet.
            unsafe { libc::kill(child.id() as i32, signal); }
        }
        if asked.is_some_and(|a| a.elapsed() > late) { child.kill().ok(); }
    };
    Ok(end.success() && asked.is_none())
}
/// All that it says, if it goes well and that's no more than `most`.
pub fn said(c: &mut Command, stop: &AtomicBool, time: Duration, most: usize) -> Option<Vec<u8>> {
    let mut v = vec![];
    run(c, stop, Some(time), false, &mut |b| if v.len() <= most { v.extend_from_slice(b) }).ok().filter(|ok| *ok && v.len() <= most)?;
    Some(v)
}

/// The beginning of what it says, as much as `most`, however it ends.
pub fn begins(c: &mut Command, stop: &AtomicBool, time: Duration, most: usize) -> Vec<u8> {
    let (over, mut v) = (AtomicBool::new(false), vec![]);
    run(c, &over, Some(time), false, &mut |b| { v.extend_from_slice(b); if v.len() >= most || stop.load(Relaxed) { over.store(true, Relaxed); } }).ok();
    v.truncate(most);
    v
}

/// A folder to work in, only for us, which goes away again.
#[derive(Debug)]
pub struct Room { path: PathBuf, /** Held as long as it's in use, wherever that is. */ _held: File }
const ROOM: &str = "room-";
/// Says where it was as well, but for a full disk, which is known by its number.
pub fn at(p: &Path, e: io::Error) -> io::Error { if matches!(e.raw_os_error(), Some(libc::ENOSPC | libc::EDQUOT)) { e } else { io::Error::new(e.kind(), format!("{}: {e}", p.display())) } }
impl Room {
    pub fn new(cache: &Path) -> io::Result<Room> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        static SWEPT: Once = Once::new();
        fs::create_dir_all(cache).map_err(|e| at(cache, e))?;
        SWEPT.call_once(|| { sweep(cache); });
        loop {
            let path = cache.join(format!("{ROOM}{}-{}", std::process::id(), NEXT.fetch_add(1, Relaxed)));
            // The cache may go just then, as it was empty.
            match fs::DirBuilder::new().mode(0o700).create(&path) { Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue, Err(e) if e.kind() == io::ErrorKind::NotFound => { fs::create_dir_all(cache)?; continue } r => r.map_err(|e| at(&path, e))? }
            // Somebody who sweeps may have taken it for one that was left behind.
            if let Some(_held) = hold(&path) && path.metadata().is_ok_and(|m| _held.metadata().is_ok_and(|n| m.ino() == n.ino())) { return Ok(Room { path, _held }); }
        }
    }
    pub fn path(&self) -> &Path { &self.path }
}
impl Drop for Room { fn drop(&mut self) { remove(&self.path); } }
fn hold(p: &Path) -> Option<File> { File::options().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(p).ok().filter(|f| f.try_lock().is_ok()) }
/// Removes the workrooms in the cache whose programs were killed, which happens by itself as soon as a new one is needed. Whether there were any.
pub fn sweep(cache: &Path) -> bool {
    let mut any = false;
    for e in fs::read_dir(cache).into_iter().flatten().flatten() { if e.file_name().to_string_lossy().starts_with(ROOM) && let Some(_held) = hold(&e.path()) { remove(&e.path()); any = true; } }
    any
}
/// Removes a folder with all that's in it, however deep that goes and whatever it doesn't allow. No link is followed.
pub fn remove(d: &Path) {
    if fs::remove_dir_all(d).is_ok() || d.symlink_metadata().is_err() { return; }
    for a in [&["/usr/bin/chmod", "-R", "u+rwx", "--"][..], &["/usr/bin/rm", "-rf", "--one-file-system", "--"]] { command(a[0]).args(&a[1..]).arg(d).stdout(Stdio::null()).stderr(Stdio::null()).status().ok(); }
}

/// Leaves out of what a program says all that would have a terminal do more than show it. Colours stay, and what progress is shown with.
#[derive(Default)]
pub struct Plain { at: At, had: Vec<u8> }
#[derive(Default, Clone, Copy, PartialEq)]
enum At { #[default] Text, /** After an escape. */ Escape, /** In what follows `[`. */ Order, /** In a title or the like, up to its end. */ Word, WordEscape, /** One more. */ Skip, /** The first half of what may be a control character. */ Half }
impl Plain {
    pub fn pass(&mut self, b: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(b.len());
        for &c in b {
            self.at = match (self.at, c) {
                (At::Half, 0x80..=0x9f) => At::Text,
                (At::Half | At::Text, _) => {
                    if self.at == At::Half { out.push(0xc2); }
                    match c { 0x1b => At::Escape, 0xc2 => At::Half, b'\n' | b'\r' | b'\t' | 0x20..=0x7e | 0x80.. => { out.push(c); At::Text } _ => At::Text }
                }
                (At::Escape, b'[') => { self.had.clear(); At::Order }
                (At::Escape, b']' | b'P' | b'X' | b'^' | b'_') => At::Word,
                (At::Escape, b'(' | b')' | b'#' | b'%' | b' ') => At::Skip,
                (At::Order, b'0'..=b'9' | b';' | b':') if self.had.len() < 32 => { self.had.push(c); At::Order }
                (At::Order, b'm' | b'K') if self.had.len() < 32 => { out.extend_from_slice(b"\x1b["); out.append(&mut self.had); out.push(c); At::Text }
                (At::Order, 0x20..=0x3f) => { self.had.resize(32, b'0'); At::Order }
                (At::Word | At::WordEscape, 7) | (At::WordEscape, b'\\') => At::Text,
                (At::Word | At::WordEscape, c) => if c == 0x1b { At::WordEscape } else { At::Word },
                (At::Escape | At::Order | At::Skip, _) => At::Text,
            };
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn left(n: &str) -> usize { fs::read_dir("/proc").unwrap().flatten().filter(|e| fs::read(e.path().join("cmdline")).is_ok_and(|c| c.starts_with(n.as_bytes()))).count() }
    fn soon(f: impl Fn() -> bool) -> bool { (0..100).any(|_| { std::thread::sleep(Duration::from_millis(30)); f() }) }

    #[test]
    fn hears_the_last_words() {
        // They come just after it was looked whether there are any, and with them the end.
        let (from, to) = io::pipe().unwrap();
        let mut c = Command::new("sh");
        let mut child = c.args(["-c", "read x; echo last words"]).stdin(Stdio::piped()).stdout(to).spawn().unwrap();
        drop(c);
        let (mut go, mut v) = (child.stdin.take(), vec![]);
        let ok = attend(&mut child, from, &mut || false, (libc::SIGTERM, LATE), &mut |b| { v.extend_from_slice(b); if b.is_empty() && go.take().is_some() { std::thread::sleep(Duration::from_millis(500)); } });
        assert_eq!((ok.unwrap(), String::from_utf8(v).unwrap()), (true, "last words\n".into()));
    }
    #[test]
    fn nobody_is_left_of_what_is_watched() {
        let name = format!("simaur-left-{}", std::process::id());
        let begin = format!("for i in 1 2 3; do setsid bash -c 'exec -a {name} bash -c \"while :; do sleep 0.05; done\"' < /dev/null > /dev/null 2>&1 & done; sleep .2");
        for (end, ok) in [("exit 0", true), ("exit 3", false), ("kill -9 $$", false), ("echo here; sleep 100", false)] {
            let stop = AtomicBool::new(false);
            let r = run(watched("/usr/bin/bash").args(["-c", &format!("{begin}; {end}")]), &stop, None, true, &mut |b| if b.starts_with(b"here") { stop.store(true, Relaxed); }).unwrap();
            assert_eq!((r, left(&name)), (ok, 0), "{end}");
        }
        assert!(run(&mut watched("/nowhere"), &AtomicBool::new(false), None, true, &mut |_| {}).is_err());
        // What it says about rights and about who it is.
        let s = said(watched("/usr/bin/bash").args(["-c", "grep NoNewPrivs /proc/self/status; ls /proc/self/fd | wc -l"]), &AtomicBool::new(false), LATE, 1000).unwrap();
        assert_eq!(String::from_utf8_lossy(&s).split_whitespace().collect::<Vec<_>>(), ["NoNewPrivs:", "1", "4"]);
    }
    /// Also once this program itself was killed, which a copy of it stands for here.
    #[test]
    fn nobody_is_left_when_we_are_killed() {
        let (me, name) = (std::env::current_exe().unwrap(), format!("simaur-orphan-{}", std::process::id()));
        let mut c = Command::new(me).args(["--exact", "process::tests::waits", "--ignored"]).env("NAME", &name).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        assert!(soon(|| left(&name) == 2));
        c.kill().unwrap();
        c.wait().unwrap();
        assert!(soon(|| left(&name) == 0));
    }
    #[test]
    #[ignore = "only for the one above"]
    fn waits() {
        let Ok(name) = std::env::var("NAME") else { return };
        run(watched("/usr/bin/bash").args(["-c", &format!("setsid bash -c 'exec -a {name} sleep 60' & exec -a {name} sleep 60")]), &AtomicBool::new(false), None, true, &mut |_| {}).unwrap();
    }
    #[test]
    fn it_ends_in_time() {
        let (stop, t) = (AtomicBool::new(false), Instant::now());
        assert!(!run(command("/usr/bin/sleep").arg("60"), &stop, Some(Duration::from_millis(200)), true, &mut |_| {}).unwrap());
        assert_eq!(said(command("/usr/bin/sh").args(["-c", "echo a; echo b >&2; exec >&- 2>&-; sleep .3"]), &stop, LATE, 9).unwrap(), b"a\n");
        assert!(said(command("/usr/bin/head").args(["-c", "100000", "/dev/zero"]), &stop, LATE, 9999).is_none() && t.elapsed() < LATE);
    }
    #[test]
    fn rooms_go() {
        let d = tempfile::tempdir().unwrap();
        let mine = Room::new(d.path()).unwrap();
        let old = d.path().join("room-1-1");
        fs::create_dir_all(old.join("a/b")).unwrap();
        fs::write(old.join("a/b/c"), "x").unwrap();
        fs::set_permissions(old.join("a/b"), std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
        std::os::unix::fs::symlink("/usr", old.join("a/l")).unwrap();
        assert!(sweep(d.path()) && !sweep(d.path()));
        assert!(mine.path().exists() && !old.exists());
        let p = mine.path().to_owned();
        drop(mine);
        assert!(!p.exists());
    }
    #[test]
    fn only_what_may_be_shown() {
        let of = |s: &[u8]| { let whole = Plain::default().pass(s); let mut p = Plain::default(); let each: Vec<u8> = s.iter().flat_map(|c| p.pass(&[*c])).collect(); assert_eq!(whole, each); String::from_utf8_lossy(&whole).into_owned() };
        assert_eq!(of("\x1b[1;32m==>\x1b[0m 中文 é 10%\r20%\x1b[K\n\tx".as_bytes()), "\x1b[1;32m==>\x1b[0m 中文 é 10%\r20%\x1b[K\n\tx");
        assert_eq!(of(b"a\x1b[2J\x1b[Hb\x1b]0;title\x07c\x1b]52;c;x\x1b\\d\x1bPq\x1bx\x1b\\e\x1b(Bf\x07\x08\x7f\x00g\x1b[?25lh\x1b[9999999999999999999999999999999999999999999mi"), "abcdefghi");
        assert_eq!(of("a\u{9b}2J\u{a0}\u{85}é".as_bytes()), "a2J\u{a0}é");
    }
}
