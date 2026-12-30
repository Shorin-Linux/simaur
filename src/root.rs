//! The part that runs as root, and whoever tells it what to do.
//!
//! It believes nothing it's told. An action comes in as lines on stdin, an answer goes out as lines on stdout, and what pacman says goes to stderr as it is. There's only one kind of action: to install these packages, from pacman's own repositories or as files whose bytes follow, and to mark those the user has asked for. No path ever comes in, so there's none to swap: files are copied to where only root gets, and their sums compared. Before pacman changes anything, what it's about to do is compared with what was agreed to, and it's never asked to do more. That goes for what would be removed as well.
//!
//! One thing it does on its own. What was installed aside and isn't needed by anything goes again at the end, however that came. As long as another one of these runs, somebody may be building with it, so it's only remembered, and the last of them removes it.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime};

use crate::Fail;
use crate::build::{Built, again};
use crate::check::{self, Item, is_name, is_sum};
use crate::pacman::{self, Far, clean, locals, noted};
use crate::plan::{Gone, sum_of};
use crate::process::{Room, attend, bare, sweep};

/// Where files are put that only root may touch, and in it what was only installed aside and is still there.
const HOME: &str = "/var/cache/simaur";
const TOOLS: &str = "tools";
/// Every one of these has a share in this as long as it runs, so that the last one knows that it is.
const RUNS: &str = "/run/simaur.lock";
/// What decides about the language pacman speaks.
const LANGUAGE: [&str; 4] = ["LANG", "LANGUAGE", "LC_ALL", "LC_MESSAGES"];
/// More than any action is.
const LONG: usize = 4 << 20;
const MOST: u64 = 64 << 30;
/// How often it looks whether somebody else is done, how long it waits for them, and how long pacman has to end when it's to stop.
const SOON: Duration = Duration::from_millis(300);
const PATIENCE: Duration = Duration::from_secs(900);
const LATE: Duration = Duration::from_secs(60);

/// Why a package is there once it's installed. One that was there before is never less than it was.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason { /** The user wants it. */ Own, /** Something else does. */ Other, /** The same, but it goes again at the end unless something needs it by then. */ Aside }
impl Reason {
    fn name(self) -> &'static str { match self { Reason::Own => "own", Reason::Other => "other", Reason::Aside => "aside" } }
    fn read(s: &str) -> Option<Self> { [Reason::Own, Reason::Other, Reason::Aside].into_iter().find(|r| r.name() == s) }
}
/// What has to be run as root: pacman is to install these at once, and nothing but what's in `plan`.
#[derive(Debug)]
pub struct Action<'a> {
    /** Those that are there already and are to stay: as the user's own, or for others if somebody has only built with them so far. */ pub mark: Vec<(Item, Reason)>,
    /** What's to be installed, by its repository. That's `local` for all of them if they're files. */ pub want: Vec<(Item, Reason)>,
    /** The files, in the same order. */ pub files: Vec<&'a Built>,
    pub plan: Vec<Item>, /** Installed ones that may be removed, as they can't be there together with a new one. */ pub gone: Vec<Gone>,
}
/// What it says meanwhile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Told { /** Somebody else is installing something. */ Waits, /** So many bytes of all that has to be downloaded have come. */ Loads { have: u64, all: u64 }, /** From now on it can't be stopped. */ Writes }

/// The part that runs as root, once it runs.
pub struct Root { child: Child, to: ChildStdin, from: ChildStdout, had: Vec<u8> }
impl Root {
    /// `c` has to run [`serve`] as root, however it gets there. It's given stdin and stdout, and what pacman says goes to its stderr. That's `Locked` if nothing could be installed as long as somebody who was cut off has pacman's lock.
    pub fn start(c: &mut Command, stop: &AtomicBool) -> Result<Root, Fail> {
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|_| Fail::Root)?;
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else { return Err(Fail::Root) };
        let mut r = Root { child, to, from, had: vec![] };
        let own: String = LANGUAGE.iter().filter_map(|k| std::env::var(k).ok().filter(|v| is_plain(v)).map(|v| format!("set {k} {v}\n"))).collect();
        // It has ended already if the user couldn't become root, and then nobody reads that.
        r.to.write_all(format!("{own}hello\n").as_bytes()).ok();
        let l = r.line(&mut |r| {
            if !stop.load(Relaxed) { return true; }
            // Whoever asks for the password may not be ours to end, but has nobody left to ask once this program is gone.
            // SAFETY: a child of ours that nobody has waited for yet.
            unsafe { libc::kill(r.child.id() as i32, libc::SIGTERM); }
            for _ in 0..10 { if !matches!(r.child.try_wait(), Ok(None)) { break; } std::thread::sleep(Duration::from_millis(100)); }
            false
        });
        match l.as_deref() {
            Some("ready") => Ok(r),
            _ if stop.load(Relaxed) => {
                // Whoever asks may take longer to end than anybody wants to wait.
                let Root { mut child, .. } = r;
                if matches!(child.try_wait(), Ok(None)) { std::thread::spawn(move || child.wait()); }
                Err(Fail::Stopped)
            }
            l => { let why = if l == Some("locked") { Fail::Locked } else { Fail::Root }; r.end(); Err(why) }
        }
    }
    /// The next line. None if there's none any more, or if `on` doesn't want to wait for it any longer.
    fn line(&mut self, on: &mut dyn FnMut(&mut Self) -> bool) -> Option<String> {
        loop {
            if let Some(i) = self.had.iter().position(|b| *b == b'\n') { let l: Vec<u8> = self.had.drain(..=i).collect(); return String::from_utf8(l[..i].to_vec()).ok(); }
            let mut f = libc::pollfd { fd: self.from.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: a descriptor of ours.
            if unsafe { libc::poll(&mut f, 1, 100) } > 0 { let mut b = [0; 4096]; match self.from.read(&mut b) { Ok(0) | Err(_) => return None, Ok(n) => self.had.extend_from_slice(&b[..n]) } }
            if !on(self) { return None; }
        }
    }
    /// Has it done, or stopped as long as that's possible. After that the next one may follow.
    pub fn run(&mut self, a: &Action, stop: &AtomicBool, tell: &mut dyn FnMut(Told)) -> Result<(), Fail> {
        self.to.write_all(a.write().as_bytes()).map_err(|_| Fail::Lost)?;
        for f in &a.files { let n = io::copy(&mut again(&f.file)?.take(f.size), &mut self.to).map_err(|_| Fail::Lost)?; if n != f.size { return Err(Fail::Changed); } }
        let mut told = false;
        // It's told once that it's to stop.
        let on = &mut |r: &mut Self| { if !told && stop.load(Relaxed) { told = true; r.to.write_all(b"cancel\n").ok(); } true };
        loop { match self.line(on).ok_or(Fail::Lost)?.as_str() { l if l.starts_with("load ") => { let mut w = l.split(' ').skip(1).map(|n| n.parse().unwrap_or(0)); tell(Told::Loads { have: w.next().unwrap_or(0), all: w.next().unwrap_or(0) }); } "wait" => tell(Told::Waits), "write" => tell(Told::Writes), "done" => return Ok(()), l => return Err(said(l)) } }
    }
    /// Nothing follows. What was installed aside and that nothing needs is removed, and what that was comes back.
    pub fn end(self) -> Vec<String> {
        let Root { mut child, to, from, had } = self;
        drop(to);
        let mut s = String::from_utf8_lossy(&had).into_owned();
        io::BufReader::new(from).read_to_string(&mut s).ok();
        child.wait().ok();
        s.lines().filter_map(|l| l.strip_prefix("gone ")).map(str::to_owned).collect()
    }
}
fn is_plain(v: &str) -> bool { v.len() < 100 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.@:-".contains(&b)) }

/// The answers that say why something isn't done.
fn say_why(f: &Fail) -> String {
    let words = |v: &[String]| v.iter().map(|w| format!(" {w}")).collect::<String>();
    match f {
        Fail::Locked => "locked".into(), Fail::Space => "space".into(), Fail::Stopped => "stopped".into(), Fail::Changed => "changed".into(), Fail::Offline => "offline".into(), Fail::Files => "files".into(),
        Fail::Outdated(v) => format!("outdated{}", words(v)), Fail::Breaks { broken, .. } => format!("breaks{}", words(broken)), Fail::Needs { what, by } => format!("needs {what} {by}"), Fail::Conflict(a, b) => format!("conflict {a} {b}"), Fail::Other(s) => format!("other {}", clean(s)), f => format!("other {f:?}"),
    }
}
fn said(l: &str) -> Fail {
    let (k, rest) = l.split_once(' ').unwrap_or((l, ""));
    let words = || rest.split_whitespace().map(clean).collect::<Vec<_>>();
    let two = || { let mut w = words().into_iter(); (w.next().unwrap_or_default(), w.next().unwrap_or_default()) };
    match k {
        "locked" => Fail::Locked, "space" => Fail::Space, "stopped" => Fail::Stopped, "changed" => Fail::Changed, "offline" => Fail::Offline, "files" => Fail::Files,
        "outdated" => Fail::Outdated(words()), "breaks" => Fail::Breaks { broken: words(), gone: vec![] }, "needs" => { let (what, by) = two(); Fail::Needs { what, by } } "conflict" => { let (a, b) = two(); Fail::Conflict(a, b) } _ => Fail::Other(clean(rest)),
    }
}
impl Action<'_> {
    /// As it goes to the other side, without the files' bytes.
    fn write(&self) -> String {
        let line = |k: &str, i: &Item| format!("{k} {} {} {}\n", i.repo, i.name, i.version);
        let mut s = format!("{}\n", if self.files.is_empty() { "get" } else { "put" });
        for (i, r) in &self.mark { s += &line(&format!("mark {}", r.name()), i); }
        if self.files.is_empty() { for (i, r) in &self.want { s += &line(&format!("want {}", r.name()), i); } }
        for (f, (_, r)) in self.files.iter().zip(&self.want) { s += &format!("file {} {} {} {} {}\n", r.name(), f.size, f.sum, f.local.name, f.local.version); }
        for i in &self.plan { s += &line("plan", i); }
        for g in &self.gone { s += &format!("gone local {} {}\n", g.name, g.version); }
        s + "go\n"
    }
}

#[derive(Debug, PartialEq)]
struct Sent { size: u64, sum: String }
/// An action as it came in.
#[derive(Debug, PartialEq, Default)]
struct Job { mark: Vec<(Item, Reason)>, want: Vec<(Item, Reason)>, files: Vec<Sent>, plan: Vec<Item>, gone: Vec<Item> }
impl Job {
    fn read(lines: &[String]) -> Option<Self> {
        let (kind, rest) = lines.split_first()?;
        let put = match kind.as_str() { "get" => false, "put" => true, _ => return None };
        let mut j = Job::default();
        for l in rest {
            let (k, v) = l.split_once(' ')?;
            let local = |v: &str| Item::read(v).filter(|i| i.repo == "local");
            match k {
                "want" if !put => { let (r, v) = v.split_once(' ')?; j.want.push((Item::read(v).filter(|i| i.repo != "local")?, Reason::read(r)?)); }
                "mark" => { let (r, v) = v.split_once(' ')?; j.mark.push((local(v)?, Reason::read(r).filter(|r| *r != Reason::Aside)?)); }
                "gone" => j.gone.push(local(v)?),
                "plan" => j.plan.push(Item::read(v)?),
                "file" if put => {
                    let [reason, size, sum, name, version] = v.split(' ').collect::<Vec<_>>()[..] else { return None };
                    let size = size.parse().ok().filter(|n| (1..=MOST).contains(n))?;
                    if !is_sum(sum) { return None; }
                    j.files.push(Sent { size, sum: sum.into() });
                    j.want.push((local(&format!("local {name} {version}"))?, Reason::read(reason)?));
                }
                _ => return None,
            }
        }
        // All that's asked for has to be in the plan, nothing else in there is a file, and what's to be there afterwards doesn't go.
        let known = j.want.iter().all(|w| j.plan.contains(&w.0)) && j.plan.iter().filter(|p| p.repo == "local").count() == j.files.len();
        (known && j.gone.iter().all(|g| !j.plan.iter().chain(j.mark.iter().map(|m| &m.0)).any(|p| p.name == g.name)) && !(j.want.is_empty() && j.mark.is_empty())).then_some(j)
    }
}

struct Input { bytes: Vec<u8>, over: bool }
impl Input {
    fn more(&mut self) -> bool {
        let mut b = [0u8; 1 << 16];
        let n = io::stdin().lock().read(&mut b).unwrap_or(0);
        self.bytes.extend_from_slice(&b[..n]);
        self.over = n == 0;
        n > 0
    }
    fn line(&mut self) -> Option<String> {
        loop {
            if let Some(i) = self.bytes.iter().position(|b| *b == b'\n') { let l: Vec<u8> = self.bytes.drain(..=i).collect(); return String::from_utf8(l[..i].to_vec()).ok(); }
            if self.bytes.len() > LONG || !self.more() { return None; }
        }
    }
    /// What pacman's to speak.
    fn hello(&mut self) -> Option<Vec<(&'static str, String)>> {
        let mut v = vec![];
        loop { let l = self.line()?; if l == "hello" { return Some(v); } let (k, w) = l.strip_prefix("set ")?.split_once(' ')?; v.push((*LANGUAGE.iter().find(|n| **n == k)?, is_plain(w).then(|| w.to_owned())?)); if v.len() > LANGUAGE.len() { return None; } }
    }
    /// The next action. None once nobody's there, or if it can't be understood.
    fn job(&mut self) -> Option<Job> {
        let mut lines = vec![];
        loop {
            let l = self.line()?;
            // One for the action before, which was over by then.
            if lines.is_empty() && l == "cancel" { continue; }
            if l == "go" { return Job::read(&lines); }
            lines.push(l);
            if lines.len() > 20_000 { return None; }
        }
    }
    /// Whether it's to stop, or nobody's there any more. Doesn't wait.
    fn wants_out(&mut self) -> bool {
        let mut f = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        // SAFETY: one descriptor of ours.
        if !self.over && unsafe { libc::poll(&mut f, 1, 0) } > 0 { self.more(); }
        self.over || self.bytes.starts_with(b"cancel\n")
    }
    /// Copies one file from here, all of it whatever becomes of it, so that what comes next is what it's taken for.
    fn take(&mut self, to: &Path, f: &Sent) -> Result<(), Fail> {
        let mut o = File::options().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(to);
        let mut left = f.size;
        while left > 0 {
            if self.bytes.is_empty() && !self.more() { return Err(Fail::Stopped); }
            let n = (self.bytes.len() as u64).min(left) as usize;
            if let Ok(w) = &mut o && let Err(e) = w.write_all(&self.bytes[..n]) { o = Err(e); }
            self.bytes.drain(..n);
            left -= n as u64;
        }
        o?;
        if sum_of(File::open(to)?)? == f.sum { Ok(()) } else { Err(Fail::Changed) }
    }
}
/// One line for the other side, which may be gone.
fn say(l: &str) { let mut o = io::stdout().lock(); o.write_all(format!("{}\n", l.replace('\n', " ")).as_bytes()).and_then(|()| o.flush()).ok(); }

/// Does as root what comes in on stdin, until nothing comes any more. For a program that does nothing else, before it has done anything. Says whether it could begin at all.
pub fn serve() -> bool {
    // SAFETY: only system calls, before there's anything else.
    unsafe {
        // Whatever else we were given isn't ours, and pacman and what it runs would get it too.
        libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32);
        if libc::geteuid() != 0 { return false; }
        libc::umask(0o022);
        // A key in the terminal or its end is no reason to stop half way. Whoever told us what to do says when that's possible.
        libc::setsid();
        for s in STAYS { libc::signal(s, libc::SIG_IGN); }
    }
    let mut input = Input { bytes: vec![], over: false };
    let (true, Some(set)) = (std::env::set_current_dir("/").is_ok(), input.hello()) else { return false };
    // SAFETY: there's only this thread yet. pacman's own words are looked for in the same language.
    unsafe {
        for k in LANGUAGE { std::env::remove_var(k); }
        for (k, v) in &set { std::env::set_var(k, v); }
        libc::setlocale(libc::LC_ALL, c"".as_ptr());
    }
    // From now on nothing goes that was only there for building.
    let Some(runs) = Runs::new(&mut input) else { return true };
    // That would only show once something has been built.
    if is_left() { say("locked"); } else {
        say("ready");
        while let Some(j) = input.job() { match j.run(&mut input, &set) { Ok(()) => say("done"), Err(f) => say(&say_why(&f)) } }
    }
    if let Some(_last) = runs.last() { clear(&set); fs::remove_file(RUNS).ok(); }
    // Whoever told us what to do may have been killed, and what they had begun goes on for a moment.
    for _ in 0..20 { if !sweep(Path::new(HOME)) { break; } std::thread::sleep(SOON); }
    fs::remove_dir(HOME).ok();
    true
}
const STAYS: [i32; 6] = [libc::SIGINT, libc::SIGQUIT, libc::SIGHUP, libc::SIGTERM, libc::SIGTSTP, libc::SIGPIPE];

/// Its share in `RUNS`.
struct Runs(File);
impl Runs {
    /// Waits while the last one before it removes what was only there for building. None if nobody wants it any more.
    fn new(input: &mut Input) -> Option<Self> {
        loop {
            let f = File::options().write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(RUNS).ok()?;
            while matches!(f.try_lock_shared(), Err(fs::TryLockError::WouldBlock)) { if input.wants_out() { return None; } std::thread::sleep(SOON); }
            // The last one may have taken it away meanwhile.
            if fs::symlink_metadata(RUNS).is_ok_and(|m| f.metadata().is_ok_and(|n| n.ino() == m.ino())) { return Some(Runs(f)); }
        }
    }
    /// If nobody else has one it's the last, and nobody new begins as long as it has this. If two of them end at once, the one that asks later is the last, as the other has given up its share by then.
    fn last(self) -> Option<Self> { self.0.unlock().ok()?; self.0.try_lock().ok()?; Some(self) }
}

type Set<'a> = &'a [(&'static str, String)];
impl Job {
    fn run(mut self, input: &mut Input, set: Set) -> Result<(), Fail> {
        let room = if self.files.is_empty() { None } else { Some(Room::new(Path::new(HOME))) };
        let (mut what, mut bad) = (vec![], None);
        for (i, f) in self.files.iter().enumerate() {
            let to = match &room { Some(Ok(r)) => r.path().join(format!("{i}.pkg.tar")), _ => "/dev/null/x".into() };
            if let Err(e) = input.take(&to, f) { bad.get_or_insert(e); }
            what.push(to.to_string_lossy().into_owned());
        }
        let _room = room.transpose()?;
        if let Some(e) = bad { return Err(e); }
        // Somebody may have installed or removed some of it meanwhile.
        let l = locals();
        if !self.mark.iter().all(|m| l.iter().any(|l| l.name == m.0.name)) { return Err(Fail::Changed); }
        self.mark(&l, input, set)?;
        if self.files.is_empty() {
            self.want.retain(|(w, _)| !l.iter().any(|l| l.name == w.name && l.version == w.version));
            what = self.want.iter().map(|(w, _)| format!("{}/{}", w.repo, w.name)).collect();
        }
        if what.is_empty() { return Ok(()); }
        let mut once = false;
        patiently(input, &mut |input| match self.go(&what, input, set) {
            // pacman has removed the file that was damaged, so it's downloaded anew.
            Err(Fail::Other(s)) if s == DAMAGED && !once => { once = true; self.go(&what, input, set) }
            r => r,
        })
    }
    fn go(&self, what: &[String], input: &mut Input, set: Set) -> Result<(), Fail> {
        let get = self.files.is_empty();
        let (now, l) = (pacman::plan_by(if get { "-Sp" } else { "-Up" }, what)?, locals());
        self.agrees(&now, &l)?;
        // pacman's lists may be others by the time it's called again, and then it would take what nobody has agreed to.
        let what: &[String] = &if get { self.want.iter().map(|(w, _)| format!("{}/{}={}", w.repo, w.name, w.version)).collect() } else { what.to_vec() };
        // Downloading can be stopped, and does nothing to the system.
        let loads: Vec<(u64, String)> = now.iter().filter(|f| f.size > 0 && f.item.repo != "local").map(|f| (f.size, f.file.clone())).collect();
        if !loads.is_empty() { let mut l = Load::new(&loads); pacman_does(&["-Sw"], what, Some(input), set, &mut || l.tell())?; }
        if input.wants_out() { return Err(Fail::Stopped); }
        let new: Vec<(&str, Reason)> = now.iter().filter(|f| !l.iter().any(|l| l.name == f.item.name)).map(|f| (f.item.name.as_str(), self.want.iter().find(|w| w.0 == f.item).map_or(Reason::Aside, |w| w.1))).collect();
        // It may be cut off at any time from now on.
        note(&new.iter().filter(|n| n.1 == Reason::Aside).map(|n| n.0).collect::<Vec<_>>(), true)?;
        say("write");
        // As long as all of them are new, they're for others until it's said otherwise. pacman would forget that of those the user has already.
        let all = new.len() == now.len();
        let mut how = vec![if get { "-S" } else { "-U" }];
        if all { how.push("--asdeps"); }
        // The answer to whether something in the way is to be removed, which is no otherwise. What that would be was compared before.
        if !self.gone.is_empty() { how.push("--ask=4"); }
        pacman_does(&how, what, None, set, &mut || {})?;
        let others: Vec<String> = new.iter().filter(|n| n.1 != Reason::Own && !all).map(|n| n.0.to_owned()).collect();
        if !others.is_empty() { patiently(input, &mut |_| pacman_does(&["-D", "--asdeps"], &others, None, set, &mut || {}))?; }
        self.mark(&locals(), input, set)
    }
    /// Those the user wants and that are there are marked so. They don't go at the end, whoever has installed them, and neither do those that are wanted for something else.
    fn mark(&self, l: &[pacman::Local], input: &mut Input, set: Set) -> Result<(), Fail> {
        let of = |r: Reason| self.mark.iter().chain(&self.want).filter(|w| w.1 == r && l.iter().any(|l| l.name == w.0.name && pacman::is_for_others(l))).map(|w| w.0.name.clone()).collect::<Vec<_>>();
        let (own, others, borrowed) = (of(Reason::Own), of(Reason::Other), borrowed());
        note(&own.iter().chain(others.iter().filter(|n| borrowed.contains_key(*n))).map(String::as_str).collect::<Vec<_>>(), false)?;
        if own.is_empty() { return Ok(()); }
        patiently(input, &mut |_| pacman_does(&["-D", "--asexplicit"], &own, None, set, &mut || {}))
    }
    /// Whether what pacman would do now is no more than what was agreed to.
    fn agrees(&self, now: &[Far], l: &[pacman::Local]) -> Result<(), Fail> {
        for f in now {
            if f.item.repo != "local" && l.iter().any(|l| l.name == f.item.name && l.version != f.item.version) { return Err(Fail::Outdated(vec![f.item.name.clone()])); }
            // A package that was built can need something its recipe hadn't said.
            if !self.plan.contains(&f.item) { return Err(if self.files.is_empty() || f.item.repo == "local" { Fail::Changed } else { Fail::Needs { what: f.item.name.clone(), by: self.want[0].0.name.clone() } }); }
        }
        if !self.files.is_empty() && !self.want.iter().all(|w| now.iter().any(|f| f.item == w.0)) { return Err(Fail::Changed); }
        let new: Vec<pacman::Local> = now.iter().map(|f| f.local.clone()).collect();
        match pacman::conflicts(&new, l).into_iter().find(|(l, _)| !self.gone.iter().any(|g| g.name == l.name && g.version == l.version)) { Some((l, by)) => Err(Fail::Conflict(by, l.name)), None => Ok(()) }
    }
}

/// Has pacman do something once nobody else is installing anything, and again if somebody was faster.
fn patiently(input: &mut Input, f: &mut dyn FnMut(&mut Input) -> Result<(), Fail>) -> Result<(), Fail> {
    for _ in 0..20 {
        free(input)?;
        match f(input) { Err(Fail::Locked) => { say("wait"); std::thread::sleep(SOON); } r => return r }
    }
    Err(Fail::Locked)
}
/// Whether whoever has left pacman's lock there was cut off. One that's just being made isn't open for a moment.
fn is_left() -> bool { (0..4).all(|n| { if n > 0 { std::thread::sleep(SOON); } Path::new(check::LOCK).symlink_metadata().is_ok() && !check::is_busy() }) }
/// Waits while somebody else is installing something, which pacman wouldn't. If nobody has the lock, whoever left it there was cut off.
fn free(input: &mut Input) -> Result<(), Fail> {
    let (begun, mut told, mut left) = (Instant::now(), false, 0);
    while Path::new(check::LOCK).symlink_metadata().is_ok() {
        if input.wants_out() { return Err(Fail::Stopped); }
        left = if check::is_busy() { 0 } else { left + 1 };
        if left > 3 || begun.elapsed() > PATIENCE { return Err(Fail::Locked); }
        if left == 0 && !told { say("wait"); told = true; }
        std::thread::sleep(SOON);
    }
    Ok(())
}

/// How much of what pacman downloads has come. It goes on where it was the last time, and what it says is to come is only the rest.
struct Load<'a> { v: &'a [(u64, String)], stores: Vec<PathBuf>, /** Its folders for unfinished downloads that were there before. It never uses one again. */ old: Vec<PathBuf>, before: Vec<u64>, told: Instant }
impl<'a> Load<'a> {
    fn new(v: &'a [(u64, String)]) -> Self {
        let stores: Vec<PathBuf> = pacman::setting("CacheDir").into_iter().map(PathBuf::from).collect();
        Load { v, old: unfinished(&stores), before: there(&stores, v), stores, told: Instant::now() }
    }
    fn tell(&mut self) {
        if self.told.elapsed() < SOON { return; }
        self.told = Instant::now();
        let dirs: Vec<PathBuf> = self.stores.iter().cloned().chain(unfinished(&self.stores).into_iter().filter(|d| !self.old.contains(d))).collect();
        let have: u64 = there(&dirs, self.v).iter().zip(&self.before).zip(self.v).map(|((n, b), l)| n.saturating_sub(*b).min(l.0)).sum();
        say(&format!("load {have} {}", self.v.iter().map(|l| l.0).sum::<u64>()));
    }
}
fn unfinished(stores: &[PathBuf]) -> Vec<PathBuf> { stores.iter().flat_map(|s| fs::read_dir(s).into_iter().flatten().flatten()).filter(|e| e.file_name().to_string_lossy().starts_with("download-")).map(|e| e.path()).collect() }
/// How many bytes of each of these are in one of the folders. Unfinished ones have another name.
fn there(dirs: &[PathBuf], v: &[(u64, String)]) -> Vec<u64> { v.iter().map(|(_, n)| dirs.iter().flat_map(|d| [d.join(n), d.join(format!("{n}.part"))]).filter_map(|p| fs::symlink_metadata(p).ok()).map(|m| m.len()).max().unwrap_or(0)).collect() }

/// Runs pacman, whose words go to stderr in the user's language. With `input` it can be stopped. It has a session of its own, so that it finishes what it has begun whatever becomes of us.
fn pacman_does(how: &[&str], what: &[String], mut input: Option<&mut Input>, set: Set, tick: &mut dyn FnMut()) -> Result<(), Fail> {
    let (from, to) = io::pipe()?;
    let mut c = bare("/usr/bin/pacman");
    c.args(how).args(["--noconfirm", "--"]).args(what).env("HOME", "/root").env_remove("LC_ALL").envs(set.iter().map(|(k, v)| (*k, v))).current_dir("/").stdout(io::stderr().as_fd().try_clone_to_owned()?).stderr(to);
    // SAFETY: only system calls between fork and exec.
    unsafe { c.pre_exec(|| { libc::setsid(); for s in STAYS { libc::signal(s, if s == libc::SIGPIPE { libc::SIG_IGN } else { libc::SIG_DFL }); } Ok(()) }); }
    let mut child = c.spawn()?;
    drop(c);
    let (mut end, mut stopped) = (vec![], false);
    let ok = attend(&mut child, from, &mut || { stopped |= input.as_mut().is_some_and(|i| i.wants_out()); stopped }, (libc::SIGINT, LATE), &mut |b| { tick(); io::stderr().write_all(b).ok(); end.extend_from_slice(b); if end.len() > LONG { end.drain(..LONG / 2); } })?;
    if stopped { return Err(Fail::Stopped); }
    if ok { Ok(()) } else { Err(failed(&String::from_utf8_lossy(&end), &|domain, s| translated(domain, s))) }
}
unsafe extern "C" { fn dgettext(domain: *const libc::c_char, text: *const libc::c_char) -> *const libc::c_char; }
fn translated(domain: &str, s: &str) -> String {
    let (d, t) = (std::ffi::CString::new(domain).unwrap_or_default(), std::ffi::CString::new(s).unwrap_or_default());
    // SAFETY: two texts that end where they should, and what comes back stays or is the second of them.
    unsafe { std::ffi::CStr::from_ptr(dgettext(d.as_ptr(), t.as_ptr())) }.to_string_lossy().into_owned()
}
const DAMAGED: &str = "invalid or corrupted package (checksum)";
/// Why pacman didn't do it, by the short reasons it has for that.
fn failed(out: &str, of: &dyn Fn(&str, &str) -> String) -> Fail {
    let alpm = |s: &str| out.contains(&of("libalpm", s));
    if alpm("unable to lock database") { return Fail::Locked; }
    // In a chroot whose folder isn't a mount point pacman can't tell how much is free.
    let root = of("libalpm", "could not determine root mount point %s\n");
    if out.contains(root.replace("%s", "/").trim()) { return Fail::Other(root.replace("%s", "/").trim().into()); }
    if alpm("not enough free disk space") || out.contains(&of("libc", "No space left on device")) || out.contains(&of("libc", "Disk quota exceeded")) || ["Failure writing output to destination", "client returned ERROR on write", "Failed writing received data to disk"].iter().any(|s| out.contains(s)) { return Fail::Space; }
    if alpm("conflicting files") { return Fail::Files; }
    // The servers have a newer one by now than pacman's lists.
    if out.contains("requested URL returned error: 404") { return Fail::Outdated(vec![]); }
    if alpm("failed to retrieve some files") { return Fail::Offline; }
    if alpm(DAMAGED) { return Fail::Other(DAMAGED.into()); }
    // Just this version isn't there any more.
    if of("pacman", "target not found: %s\n").split_once("%s").is_some_and(|(a, _)| out.lines().any(|l| l.contains(a) && l.contains('='))) { return Fail::Changed; }
    // Whoever signed it isn't known yet.
    if alpm("invalid or corrupted package (PGP signature)") { return Fail::Outdated(vec![]); }
    // What went wrong comes last but for how many weren't installed then, which begins like nothing else.
    let begin = of("pacman", "error: ");
    Fail::Other(clean(out.lines().rfind(|l| l.starts_with(&begin)).map(|l| &l[begin.len()..]).or_else(|| out.lines().rfind(|l| !l.trim().is_empty())).unwrap_or("pacman")))
}

/// Remembers what's to go once nobody builds anything any more, and that it isn't there yet, or else that it's to stay after all. Only for whoever has a share in `RUNS`.
fn note(names: &[&str], goes: bool) -> Result<(), Fail> {
    if names.is_empty() { return Ok(()); }
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    fs::create_dir_all(HOME)?;
    let mut f = File::options().append(true).create(true).mode(0o644).open(Path::new(HOME).join(TOOLS))?;
    f.write_all(names.iter().map(|n| if goes { format!("{n} {now}\n") } else { format!("{n} -\n") }).collect::<String>().as_bytes())?;
    Ok(f.sync_all()?)
}
/// What's only there as long as somebody builds with it. Everybody may know that.
pub fn borrowed() -> HashMap<String, u64> { remembered(&fs::read_to_string(Path::new(HOME).join(TOOLS)).unwrap_or_default()) }
/// Since when each of those is to go.
fn remembered(s: &str) -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for (n, t) in s.lines().filter_map(|l| l.split_once(' ')).filter(|l| is_name(l.0)) { if t == "-" { m.remove(n); } else if let Ok(t) = t.parse::<u64>() { m.entry(n.to_owned()).or_insert(t); } }
    m
}
/// Of these, those that nothing needs but one of themselves.
fn unneeded(mut v: Vec<String>, l: &[pacman::Local]) -> Vec<String> {
    loop {
        let goes = |n: &str| v.iter().any(|g| g == n);
        let (go, stay): (Vec<_>, Vec<_>) = l.iter().partition(|l| goes(&l.name));
        // What something that stays needs, unless another one that stays would do.
        let kept: Vec<String> = go.iter().filter(|g| stay.iter().any(|s| s.depends.iter().any(|d| g.serves(d) && !stay.iter().any(|o| o.serves(d))))).map(|g| g.name.clone()).collect();
        if kept.is_empty() { return go.into_iter().map(|g| g.name.clone()).collect(); }
        v.retain(|n| !kept.contains(n));
    }
}
/// Removes what was only there for building. What something needs stays, and what the user has asked for since.
fn clear(set: Set) {
    let f = Path::new(HOME).join(TOOLS);
    // Whoever told us what to do is gone, so this waits for the others on its own. Only after that it's known what they've done.
    for _ in 0..400 {
        if f.symlink_metadata().is_err() { return; }
        if Path::new(check::LOCK).symlink_metadata().is_ok() { if is_left() { return; } std::thread::sleep(SOON); continue; }
        let (since, l) = (borrowed(), locals());
        let is_aside = |l: &pacman::Local| since.get(&l.name).is_some_and(|t| pacman::is_for_others(l) && noted(&l.name, &l.version, "INSTALLDATE").and_then(|d| d.parse::<u64>().ok()).is_some_and(|d| d >= *t));
        let v = unneeded(l.iter().filter(|l| is_aside(l)).map(|l| l.name.clone()).collect(), &l);
        if !v.is_empty() { match pacman_does(&["-Rn"], &v, None, set, &mut || {}) { Ok(()) => {} Err(Fail::Locked) => continue, Err(_) => return } }
        for n in &v { say(&format!("gone {n}")); }
        fs::remove_file(f).ok();
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pacman::tests::l;
    fn job(s: &str) -> Option<Job> { Job::read(&s.lines().map(str::to_owned).collect::<Vec<_>>()) }

    #[test]
    fn how_much_has_come() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("download-x");
        fs::create_dir(&d).unwrap();
        for (p, n) in [(t.path().join("a"), 8), (t.path().join("b.part"), 5), (d.join("b.part"), 9), (d.join("c"), 7)] { fs::write(p, vec![0; n]).unwrap(); }
        let v = ["a", "b", "c", "none"].map(|n| (10, n.to_owned()));
        assert_eq!((there(&[t.path().into()], &v), unfinished(&[t.path().into()])), (vec![8, 5, 0, 0], vec![d.clone()]));
        assert_eq!(there(&[t.path().into(), d], &v), [8, 9, 7, 0]);
    }
    #[test]
    fn takes_only_what_is_whole() {
        let sum = "0f".repeat(32);
        let j = job("get\nmark own local here 1-1\nwant own extra gtk3 1:3-1\nplan extra gtk3 1:3-1\nplan core glib 2-1\ngone local old 1-1").unwrap();
        assert_eq!((j.mark.len(), j.want[0].1, j.plan.len(), j.gone.len()), (1, Reason::Own, 2, 1));
        assert!(job("get\nwant aside extra a 1\nplan extra a 1").unwrap().want[0].1 == Reason::Aside && job(&format!("put\nfile other 5 {sum} simv 1-1\nplan local simv 1-1")).unwrap().want[0].1 == Reason::Other);
        assert!(job("get\nmark own local a 1\nmark other local b 1").is_some());
        let bad = [
            "", "get", "run\nwant own extra a 1", "get\nwant own extra a 1", "get\nwant own extra a 1\nplan extra a 2", "get\nplan extra a 1", "get --root=/x\nwant own extra a 1\nplan extra a 1", "get\nwant own local a 1\nplan local a 1",
            "get\nwant own extra --root=/tmp 1\nplan extra --root=/tmp 1", "get\nwant own ../x a 1\nplan ../x a 1", "get\nwant own extra a/b 1\nplan extra a/b 1", "get\nwant own extra a 1 --dbonly\nplan extra a 1 --dbonly", "get\nwant own extra a 1\nplan extra a 1\nplan local b 1",
            "get\nfile 1 x a 1", "get\nwant own extra a 1\nplan extra a 1\nwhatever", "put\nplan local a 1", "put\nwant own extra a 1\nplan extra a 1", "get\nwant own extra a 1\nplan extra a 1\ngone extra b 2", "get\nwant own extra a 1\nplan extra a 1\ngone local a 0",
            "get\nwant extra a 1\nplan extra a 1", "get\nwant mine extra a 1\nplan extra a 1", "get aside\nwant own extra a 1\nplan extra a 1", "get\nmark own extra a 1", "get\nmark own local -a 1", "get\nmark own local a 1\ngone local a 1", "get\nmark local a 1", "get\nmark aside local a 1",
        ];
        for b in bad { assert_eq!(job(b), None, "{b}"); }
        for f in [format!("0 {sum} a 1"), format!("-1 {sum} a 1"), format!("99999999999999999999 {sum} a 1"), format!("99999999999999 {sum} a 1"), "5 abc a 1".into(), format!("5 {sum} -a 1"), format!("5 {sum} a /1"), format!("5 {sum} a 1 x"), format!("5 {sum} b 1")] { assert_eq!(job(&format!("put\nfile own {f}\nplan local a 1")), None, "{f}"); }
        assert!(job(&format!("put\nfile 5 {sum} a 1\nplan local a 1")).is_none());
    }
    #[test]
    fn what_is_said_comes_in_whole() {
        let mut i = Input { bytes: b"set LANG zh_CN.UTF-8\nhello\ncancel\nget\nwant own extra a 1\nplan extra a 1\ngo\nget\nleave\ngo\n".to_vec(), over: true };
        assert_eq!(i.hello(), Some(vec![("LANG", "zh_CN.UTF-8".to_owned())]));
        assert!(i.job().is_some() && i.job().is_none());
        for no in ["set PATH /tmp\nhello\n", "set LANG ../x\nhello\n", "set LANG $(id)\nhello\n", "get\n"] { assert_eq!(Input { bytes: no.into(), over: true }.hello(), None, "{no}"); }
        let item = |n: &str| Item { repo: "extra".into(), name: n.into(), version: "1-1".into() };
        let d = Item { repo: "local".into(), ..item("d") };
        let a = Action { mark: vec![(d, Reason::Other)], want: vec![(item("a"), Reason::Aside), (item("b"), Reason::Own)], files: vec![], plan: vec![item("a"), item("b")], gone: vec![Gone { name: "c".into(), version: "2".into(), by: "a".into(), automatic: false }] };
        let lines: Vec<String> = a.write().lines().filter(|l| *l != "go").map(str::to_owned).collect();
        assert_eq!(Job::read(&lines), Some(Job { mark: a.mark, want: a.want, files: vec![], plan: a.plan, gone: vec![Item { repo: "local".into(), name: "c".into(), version: "2".into() }] }));
        for f in [Fail::Locked, Fail::Space, Fail::Stopped, Fail::Changed, Fail::Offline, Fail::Files, Fail::Outdated(vec!["a".into(), "b".into()]), Fail::Breaks { broken: vec!["a".into()], gone: vec![] }, Fail::Needs { what: "a>=1".into(), by: "b".into() }, Fail::Other("what is this".into()), Fail::Conflict("a".into(), "b".into())] { assert_eq!(said(&say_why(&f)), f); }
    }
    #[test]
    fn nobody_waits_for_who_asks() {
        // It takes longer to end than anybody waits for, and nothing is left of it afterwards.
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("pid");
        let mut c = Command::new("sh");
        c.args(["-c", "trap '' TERM; echo $$ > \"$0.new\"; mv \"$0.new\" \"$0\"; exec sleep 2"]).arg(&f);
        let stop = AtomicBool::new(false);
        let begun = std::thread::scope(|s| {
            let r = s.spawn(|| Root::start(&mut c, &stop).map(|_| ()));
            while !f.exists() { std::thread::sleep(Duration::from_millis(10)); }
            let now = Instant::now();
            stop.store(true, Relaxed);
            assert_eq!(r.join().unwrap(), Err(Fail::Stopped));
            now
        });
        assert!(begun.elapsed() < Duration::from_millis(1900));
        let of = Path::new("/proc").join(fs::read_to_string(&f).unwrap().trim());
        assert!(of.exists());
        for _ in 0..100 { if !of.exists() { return; } std::thread::sleep(Duration::from_millis(100)); }
        panic!("it's still there");
    }
    #[test]
    fn no_more_than_was_agreed_to() {
        let far = |r: &str, l: pacman::Local| Far { item: Item { repo: r.into(), name: l.name.clone(), version: l.version.clone() }, file: String::new(), replaces: vec![], size: 0, local: l };
        let j = job("get\nwant own extra a 1-1\nplan extra a 1-1\nplan core b 1-1\ngone local old 1-1").unwrap();
        let (a, b) = (far("extra", l("a", "1-1", &["old"], &[], &[])), far("core", l("b", "1-1", &[], &[], &[])));
        let have = |v: &str| [l("old", v, &[], &[], &[])];
        assert_eq!((j.agrees(&[a.clone(), b.clone()], &have("1-1")), j.agrees(std::slice::from_ref(&a), &[])), (Ok(()), Ok(())));
        assert_eq!(j.agrees(&[a.clone(), far("core", l("c", "1-1", &[], &[], &[]))], &[]), Err(Fail::Changed));
        assert_eq!(j.agrees(&[a.clone(), far("core", l("b", "2-1", &[], &[], &[]))], &[]), Err(Fail::Changed));
        // It would remove another one, or update one on its own.
        assert_eq!(j.agrees(std::slice::from_ref(&a), &have("2-1")), Err(Fail::Conflict("a".into(), "old".into())));
        assert_eq!(j.agrees(&[a, b], &[l("b", "0-1", &[], &[], &[])]), Err(Fail::Outdated(vec!["b".into()])));
        // What a file brings along, or isn't.
        let j = job(&format!("put\nfile own 5 {} x 1-1\nplan local x 1-1", "0f".repeat(32))).unwrap();
        let x = far("local", l("x", "1-1", &[], &[], &[]));
        assert_eq!((j.agrees(std::slice::from_ref(&x), &[]), j.agrees(&[], &[])), (Ok(()), Err(Fail::Changed)));
        assert_eq!(j.agrees(&[x, far("core", l("b", "1-1", &[], &[], &[]))], &[]), Err(Fail::Needs { what: "b".into(), by: "x".into() }));
    }
    #[test]
    fn why_pacman_did_not() {
        let same = |_: &str, s: &str| s.to_owned();
        for (s, f) in [
            ("error: failed to synchronize all databases (unable to lock database)", Fail::Locked), ("error: Partition / too full: 9 blocks needed, 1 blocks free\nerror: failed to commit transaction (not enough free disk space)", Fail::Space),
            ("error: could not determine root mount point /\nerror: not enough free disk space\nerror: failed to commit transaction (not enough free disk space)", Fail::Other("could not determine root mount point /".into())),
            ("error: failed to commit transaction (conflicting files)\nsimv: /usr/bin/simv exists in filesystem (owned by other)", Fail::Files), ("error: failed retrieving file 'x.pkg.tar.zst' from mirror : The requested URL returned error: 404\nerror: failed to commit transaction (failed to retrieve some files)", Fail::Outdated(vec![])),
            ("error: failed retrieving file 'x.pkg.tar.zst' from mirror : Could not resolve host: mirror\nerror: failed to commit transaction (failed to retrieve some files)", Fail::Offline), ("error: x: signature from \"A <a@b>\" is unknown trust\nerror: failed to commit transaction (invalid or corrupted package (PGP signature))", Fail::Outdated(vec![])), ("error: failed to commit transaction (invalid or corrupted package (checksum))", Fail::Other(DAMAGED.into())), ("a\nerror: what is this\nnothing done\n\n", Fail::Other("what is this".into())), ("a\n\n", Fail::Other("a".into())),
        ] { assert_eq!(failed(s, &same), f, "{s}"); }
        assert_eq!(failed("错误：无法提交处理 (有冲突的文件)", &|_, s| if s == "conflicting files" { "有冲突的文件".into() } else { s.into() }), Fail::Files);
        assert_eq!(translated("nowhere", "as it is"), "as it is");
    }
    #[test]
    fn what_goes_again() {
        assert_eq!(remembered("a 17\n-b 1\nc x\nd\na 20\n"), HashMap::from([("a".to_owned(), 17)]));
        // The user has asked for one of them, and later it was only there for others again.
        assert_eq!((remembered("a 17\nb 17\na -\n"), remembered("a 17\na -\na 20\n")), (HashMap::from([("b".to_owned(), 17)]), HashMap::from([("a".to_owned(), 20)])));
        let own = [l("cmake", "1", &[], &[], &["libuv"]), l("libuv", "1", &[], &[], &[]), l("app", "1", &[], &[], &["zlib"]), l("zlib", "1", &[], &[], &[]), l("rust", "1", &[], &["cargo"], &["llvm"]), l("llvm", "1", &[], &[], &[]), l("tool", "1", &[], &[], &["cargo"])];
        let of = |v: &[&str]| { let mut v = unneeded(v.iter().map(|s| s.to_string()).collect(), &own); v.sort(); v.join(" ") };
        assert_eq!((of(&["cmake", "libuv", "zlib", "rust", "llvm"]), of(&["libuv"]), of(&["gone"]), of(&["tool", "rust", "llvm"])), ("cmake libuv".into(), String::new(), String::new(), "llvm rust tool".into()));
    }
}
