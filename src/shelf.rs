//! A folder of the caller's with finished packages, and what they were made from. Whoever builds in several goes, as something has to be installed in between or as it was cut off, finds there what's done.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::Fail;
use crate::build::{Built, again};
use crate::check::{is_name, is_sum, is_version};
use crate::jail::PACKAGE;
use crate::json::Json;
use crate::pacman::{Local, noted};
use crate::plan::{Part, sum};
use crate::process::at;

/// What's in the folder, for the next time.
const LIST: &str = ".simaur";

pub struct Shelf { d: PathBuf, /** Nobody else uses the folder as long as this is open. */ _own: File, list: Vec<Lot>, /** The recipes that couldn't be built. */ bad: Vec<String> }
/// What was made from one recipe, which is known by its sum.
struct Lot { base: String, recipe: String, packages: Vec<Kept> }
/// One file, and whether it's still the same: hashing it each time would take a while.
struct Kept { size: u64, time: String, sum: String, arch: String, date: i64, local: Local }
impl Kept {
    fn file(&self) -> String { name(&self.local, &self.arch) }
    fn json(&self) -> Json {
        let l = &self.local;
        let all = |v: &[String]| Json::List(v.iter().map(Json::from).collect());
        [("name", (&l.name).into()), ("version", (&l.version).into()), ("arch", (&self.arch).into()), ("size", self.size.into()), ("time", (&self.time).into()), ("date", (&self.date.to_string()).into()), ("sum", (&self.sum).into()), ("conflicts", all(&l.conflicts)), ("provides", all(&l.provides)), ("depends", all(&l.depends))].into()
    }
    fn read(j: &Json) -> Option<Kept> {
        let text = |k: &str| j.text(k).map(str::to_owned);
        let all = |k: &str| j.list(k).iter().filter_map(|t| if let Json::Text(t) = t { Some(t.clone()) } else { None }).collect();
        let local = Local { name: text("name").filter(|n| is_name(n))?, version: text("version").filter(|v| is_version(v))?, conflicts: all("conflicts"), provides: all("provides"), depends: all("depends") };
        Some(Kept { size: j.number("size")? as u64, time: text("time")?, sum: text("sum").filter(|s| is_sum(s))?, arch: text("arch").filter(|a| is_name(a))?, date: text("date")?.parse().ok()?, local })
    }
}
fn name(l: &Local, arch: &str) -> String { format!("{}-{}-{arch}{PACKAGE}", l.name, l.version) }
fn time(m: &fs::Metadata) -> String { format!("{}.{:09}", m.mtime(), m.mtime_nsec()) }
/// A new file there. Who else may write to the folder can't lead it elsewhere with a link, which matters if this is root.
fn new_file(p: &Path) -> io::Result<File> { fs::remove_file(p).ok(); File::options().write(true).create_new(true).open(p) }
/// Stands for a recipe, with every byte of every file.
fn stamp(p: &Part) -> Result<String, Fail> {
    let heads: Vec<String> = p.recipe.files.iter().map(|f| format!("{} {} {}\n", f.path, f.runs, f.bytes.len())).collect();
    sum(p.recipe.files.iter().zip(&heads).flat_map(|(f, h)| [h.as_bytes(), f.bytes.as_slice()]))
}

impl Shelf {
    /// A folder that's new, empty or was one before. It's `DirectoryNotEmpty` if it's none of these, and `WouldBlock` if somebody else is using it.
    pub fn open(d: &Path) -> io::Result<Shelf> {
        fs::create_dir_all(d).map_err(|e| at(d, e))?;
        let own = File::open(d)?;
        // SAFETY: a descriptor of ours. Where a file system doesn't know about this, it goes on without.
        if unsafe { libc::flock(own.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 && io::Error::last_os_error().kind() == ErrorKind::WouldBlock { return Err(ErrorKind::WouldBlock.into()); }
        let mut s = Shelf { d: d.into(), _own: own, list: vec![], bad: vec![] };
        match fs::read_to_string(d.join(LIST)) {
            Ok(t) => {
                let j = Json::read(&t).unwrap_or(Json::Null);
                s.list = j.list("made").iter().filter_map(|l| Some(Lot { base: l.text("base")?.into(), recipe: l.text("recipe")?.into(), packages: l.list("packages").iter().map(Kept::read).collect::<Option<_>>()? })).collect();
                s.bad = j.list("bad").iter().filter_map(|t| if let Json::Text(t) = t { Some(t.clone()) } else { None }).collect();
            }
            Err(e) if e.kind() == ErrorKind::NotFound => { if fs::read_dir(d)?.next().is_some() { return Err(ErrorKind::DirectoryNotEmpty.into()); } s.write()?; }
            Err(e) => return Err(at(&d.join(LIST), e)),
        }
        Ok(s)
    }
    fn write(&self) -> io::Result<()> {
        let made = self.list.iter().map(|l| [("base", (&l.base).into()), ("recipe", (&l.recipe).into()), ("packages", l.packages.iter().map(Kept::json).collect::<Vec<_>>().into())].into()).collect::<Vec<_>>();
        self.put(LIST, &(Json::from([("made", made.into()), ("bad", self.bad.iter().map(Json::from).collect::<Vec<_>>().into())]).write() + "\n"))
    }
    /// Puts a text there, all of it or nothing.
    pub fn put(&self, name: &str, text: &str) -> io::Result<()> { let (to, new) = (self.d.join(name), self.d.join(format!(".{}.part", name.trim_start_matches('.')))); new_file(&new).and_then(|mut f| f.write_all(text.as_bytes())).and_then(|()| fs::rename(&new, &to)).map_err(|e| at(&to, e)) }
    pub fn path(&self, b: &Built) -> PathBuf { self.d.join(name(&b.local, &b.arch)) }

    /// All of a part, if it was made from just this recipe and is still there. What was odd about it was said when it was built.
    pub fn take(&self, p: &Part) -> Option<Vec<Built>> {
        let lot = self.list.iter().find(|l| l.base == p.recipe.base)?;
        if stamp(p).ok()? != lot.recipe { return None; }
        p.packages.iter().map(|(n, _)| {
            let k = lot.packages.iter().find(|k| k.local.name == *n)?;
            let file = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(self.d.join(k.file())).ok()?;
            let m = file.metadata().ok().filter(|m| m.is_file() && m.len() == k.size && time(m) == k.time)?;
            Some(Built { base: lot.base.clone(), file, size: m.len(), sum: k.sum.clone(), local: k.local.clone(), arch: k.arch.clone(), date: k.date, odd: vec![] })
        }).collect()
    }
    /// Keeps what a part was built into, in the place of what was there of it.
    pub fn keep(&mut self, p: &Part, v: &[Built]) -> Result<(), Fail> {
        let recipe = stamp(p)?;
        let mut packages = vec![];
        for b in v {
            let (to, new) = (self.path(b), self.d.join(".package.part"));
            let time = again(&b.file).and_then(|mut f| { let mut o = new_file(&new)?; io::copy(&mut f, &mut o)?; fs::rename(&new, &to)?; Ok(time(&o.metadata()?)) }).map_err(|e| { fs::remove_file(&new).ok(); at(&to, e) })?;
            packages.push(Kept { size: b.size, time, sum: b.sum.clone(), arch: b.arch.clone(), date: b.date, local: b.local.clone() });
        }
        let (old, mut list): (Vec<Lot>, Vec<Lot>) = std::mem::take(&mut self.list).into_iter().partition(|l| l.base == p.recipe.base);
        list.push(Lot { base: p.recipe.base.clone(), recipe, packages });
        self.list = list;
        for f in old.iter().flat_map(|l| &l.packages).map(Kept::file) { if !self.list.iter().any(|l| l.packages.iter().any(|k| k.file() == f)) { fs::remove_file(self.d.join(f)).ok(); } }
        Ok(self.write()?)
    }
    /// Whether just this one is what's installed: pacman notes when it was built, and nobody can have installed it before.
    pub fn is_there(&self, b: &Built) -> bool {
        let of = |k: &str| noted(&b.local.name, &b.local.version, k).and_then(|d| d.parse::<i64>().ok());
        of("BUILDDATE") == Some(b.date) && of("INSTALLDATE") >= fs::metadata(self.path(b)).ok().map(|m| m.mtime())
    }
    /// Remembers which parts couldn't be built, for whoever only installs something and then goes on.
    pub fn give_up(&mut self, v: &[&Part]) -> Result<(), Fail> {
        let bad = v.iter().map(|p| stamp(p)).collect::<Result<Vec<_>, _>>()?;
        if bad == self.bad { return Ok(()); }
        self.bad = bad;
        Ok(self.write()?)
    }
    pub fn gave_up(&self, p: &Part) -> bool { !self.bad.is_empty() && stamp(p).is_ok_and(|s| self.bad.contains(&s)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pacman::tests::l;
    use crate::plan::tests::part;
    fn built(d: &Path, version: &str, text: &str) -> Built {
        let f = d.join("x");
        fs::write(&f, text).unwrap();
        let file = File::open(&f).unwrap();
        fs::remove_file(f).unwrap();
        Built { base: "a".into(), file, size: text.len() as u64, sum: "0".repeat(64), local: l("a", version, &[], &["b=1"], &["c"]), arch: "any".into(), date: 5, odd: vec![] }
    }
    /// What another test starts just now has it as well for a moment.
    fn open(d: &Path) -> Shelf { loop { match Shelf::open(d) { Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::yield_now(), s => return s.unwrap() } } }
    #[test]
    fn what_is_done_is_found_again() {
        let t = tempfile::tempdir().unwrap();
        let (d, mut p) = (t.path().join("s"), part("a", ""));
        let mut s = open(&d);
        assert_eq!(Shelf::open(&d).err().map(|e| e.kind()), Some(ErrorKind::WouldBlock));
        assert!(s.take(&p).is_none());
        s.keep(&p, &[built(t.path(), "1:1-1", "one")]).unwrap();
        drop(s);
        let mut s = open(&d);
        let b = s.take(&p).unwrap();
        assert_eq!((b.len(), &b[0].local, &*b[0].arch, b[0].date, io::read_to_string(&b[0].file).unwrap()), (1, &l("a", "1:1-1", &[], &["b=1"], &["c"]), "any", 5, "one".to_owned()));
        let f = d.join("a-1:1-1-any.pkg.tar.zst");
        assert_eq!(s.path(&b[0]), f);
        // Not from another recipe, nor another file.
        let other = part("a", "\tdepends = x\n");
        assert!(s.take(&other).is_none());
        p.packages.push(("a-doc".into(), crate::For::Asked));
        assert!(s.take(&p).is_none());
        p.packages.pop();
        fs::write(&f, "two").unwrap();
        assert!(s.take(&p).is_none());
        fs::remove_file(&f).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", &f).unwrap();
        assert!(s.take(&p).is_none());
        // The next one takes its place.
        s.keep(&other, &[built(t.path(), "2-1", "three")]).unwrap();
        assert!(s.take(&other).is_some() && s.take(&p).is_none() && f.symlink_metadata().is_err());
        assert!(!s.gave_up(&p));
        s.give_up(&[&p]).unwrap();
        drop(s);
        let s = open(&d);
        assert!(s.gave_up(&p) && !s.gave_up(&other) && s.take(&other).is_some());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2);
    }
    #[test]
    fn links_lead_nowhere() {
        let t = tempfile::tempdir().unwrap();
        let (d, mine) = (t.path().join("s"), t.path().join("mine"));
        fs::write(&mine, "mine").unwrap();
        let mut s = open(&d);
        for f in [".package.part", ".simaur.part", ".list.part", "a-1-1-any.pkg.tar.zst", "list"] { std::os::unix::fs::symlink(&mine, d.join(f)).unwrap(); }
        s.keep(&part("a", ""), &[built(t.path(), "1-1", "one")]).unwrap();
        s.put("list", "text").unwrap();
        assert_eq!((fs::read_to_string(&mine).unwrap(), fs::read_to_string(d.join("a-1-1-any.pkg.tar.zst")).unwrap(), fs::read_to_string(d.join("list")).unwrap()), ("mine".into(), "one".into(), "text".into()));
    }
    #[test]
    fn only_a_folder_of_its_own() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("x"), "").unwrap();
        assert_eq!(Shelf::open(t.path()).err().map(|e| e.kind()), Some(ErrorKind::DirectoryNotEmpty));
        fs::write(t.path().join(LIST), "{broken").unwrap();
        assert!(open(t.path()).list.is_empty());
        // What leads elsewhere isn't a name.
        fs::write(t.path().join(LIST), r#"{"made":[{"base":"a","recipe":"x","packages":[{"name":"../a","version":"1-1","arch":"any","size":1,"time":"1","date":"1","sum":"0"}]}]}"#).unwrap();
        assert!(open(t.path()).list.is_empty());
    }
}
