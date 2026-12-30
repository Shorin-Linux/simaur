//! Who does it, if root started it: an ordinary user, or one that's only there for this. Nothing but installing is done as root.
//!
//! This program itself keeps a way back, for what only root can write. Whatever it starts doesn't.

use std::ffi::{CStr, CString};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

use simaur::Room;

const HOME: &str = "/var/cache/simaur";
const PASSWD: &CStr = c"/etc/passwd";
/// Nobody has these for long, so one of them is free.
const FREE: std::ops::Range<u32> = 61184..65520;

pub fn is_root() -> bool { unsafe { libc::geteuid() == 0 } }

/// Whoever it's now. Where they work goes again at the end.
pub struct User { uid: u32, pub room: Option<Room>, /** Where the list with them in it is, which only root can change. */ list: Option<Room>, /** What's to be said about one who isn't known here. */ line: Option<String>, /** It sees that on its own by now. */ apart: bool }
impl User {
    /// Becomes them, as long as this is the only thread.
    pub fn new(name: Option<&str>) -> Result<User, String> {
        let known = name.map(|n| ordinary(n).ok_or_else(|| n.to_owned())).transpose()?;
        let io = |e: std::io::Error| format!("{HOME}: {e}");
        // SAFETY: only system calls, and nothing else runs yet.
        unsafe { libc::umask(0o022); }
        let room = Room::new(Path::new(HOME)).map_err(io)?;
        let (uid, gid) = known.or_else(|| free().map(|u| (u, u))).ok_or("uid")?;
        std::os::unix::fs::chown(room.path(), Some(uid), Some(gid)).map_err(io)?;
        std::env::set_current_dir("/").map_err(io)?;
        let line = name.is_none().then(|| format!("simaur:x:{uid}:{gid}:simaur:{}:/usr/bin/nologin\n", room.path().display()));
        let n = CString::new(name.unwrap_or_default()).unwrap_or_default();
        // SAFETY: as before. What it could read before is still open to it afterwards, but not to those it starts.
        let ok = unsafe { (if name.is_some() { libc::initgroups(n.as_ptr(), gid) } else { libc::setgroups(0, std::ptr::null()) }) == 0 && libc::setresgid(gid, gid, 0) == 0 && libc::setresuid(uid, uid, 0) == 0 && libc::prctl(libc::PR_SET_DUMPABLE, 1) == 0
            // Some containers hand root's powers on to whatever is started, whoever that runs as.
            && libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0) == 0 };
        if ok { Ok(User { uid, room: Some(room), list: None, line, apart: false }) } else { Err(std::io::Error::last_os_error().to_string()) }
    }
    /// Does this as root.
    pub fn as_root<T>(&self, f: impl FnOnce() -> T) -> T {
        // SAFETY: only system calls, by the way back that was kept.
        unsafe {
            libc::seteuid(0);
            let r = f();
            if libc::seteuid(self.uid) != 0 { std::process::abort(); }
            libc::prctl(libc::PR_SET_DUMPABLE, 1);
            r
        }
    }
    /// This program is run as root all the way.
    pub fn start_as_root(c: &mut Command) {
        // SAFETY: only system calls between fork and exec.
        unsafe { c.pre_exec(|| if libc::setresuid(0, 0, 0) == 0 && libc::setresgid(0, 0, 0) == 0 && libc::setgroups(0, std::ptr::null()) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }); }
    }
    /// Programs that ask who they are get an answer, though nobody else sees one: only from here on /etc/passwd has one line more. It's to be called before each build, as a package that brings a user puts a new file there. Without it, that one has only a number.
    pub fn is_known(&mut self) {
        let Some(line) = self.line.clone() else { return };
        let now = fs::read_to_string("/etc/passwd").unwrap_or_default();
        if now.contains(&line) { return; }
        let (apart, old) = (self.apart, self.list.take());
        let mut list = None;
        // SAFETY: only system calls, on texts that end where they should. Nothing is mounted unless nobody else would see it.
        self.apart = self.as_root(|| unsafe {
            if !apart && (libc::unshare(libc::CLONE_NEWNS) != 0 || libc::mount(c"none".as_ptr(), c"/".as_ptr(), std::ptr::null(), libc::MS_REC | libc::MS_PRIVATE, std::ptr::null()) != 0) { return false; }
            drop(old);
            // It has to stay there: what has been deleted can't be mounted once more, which the sandbox does.
            let Ok(room) = Room::new(Path::new(HOME)) else { return true };
            let f = room.path().join("passwd");
            let from = CString::new(f.to_string_lossy().as_bytes()).unwrap_or_default();
            if fs::write(&f, format!("{}\n{line}", now.trim_end())).is_ok() { libc::mount(from.as_ptr(), PASSWD.as_ptr(), std::ptr::null(), libc::MS_BIND, std::ptr::null()); }
            list = Some(room);
            true
        });
        self.list = list;
        if !self.apart { self.line = None; }
    }
}
impl Drop for User { fn drop(&mut self) { let r = (self.room.take(), self.list.take()); self.as_root(|| { drop(r); fs::remove_dir(HOME).ok(); }); } }

/// Not root by another name.
pub fn ordinary(name: &str) -> Option<(u32, u32)> { known(name).filter(|k| k.0 != 0) }
fn known(name: &str) -> Option<(u32, u32)> {
    let n = CString::new(name).ok()?;
    // SAFETY: what comes back is read before anybody asks again.
    unsafe { libc::getpwnam(n.as_ptr()).as_ref().map(|p| (p.pw_uid, p.pw_gid)) }
}
/// Nobody is called that, and nobody else is using it just now.
fn free() -> Option<u32> {
    let used: Vec<u32> = fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| Some(e.metadata().ok()?.uid())).collect();
    let n = FREE.end - FREE.start;
    // SAFETY: only whether something comes back counts.
    (0..n).map(|i| FREE.start + (std::process::id() + i) % n).find(|u| !used.contains(u) && unsafe { libc::getpwuid(*u).is_null() && libc::getgrgid(*u).is_null() })
}
