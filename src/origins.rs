//! Which projects `-git` packages are made from, without asking the AUR about each of them every time. What was found out is kept as long as the recipe is the same, and Arch's own copy of the AUR says the rest in one go. It's only for finding out whether there's something newer: nothing is built from it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::check::{is_name, is_version};
use crate::fresh::FAR;
use crate::info::Info;
use crate::json::Json;
use crate::notes::{now, replace};
use crate::process::{Room, run, said};
use crate::recipe::{AUR, Ask, Found, far_git, git, infos};
use crate::web::within;
use crate::Options;

/// There, each recipe is a branch.
const COPY: &str = "https://github.com/archlinux/aur.git";
/// How long it has for its answer. If it can't be reached, the AUR still has to be asked.
const SOON: Duration = Duration::from_secs(5);
/// It's some minutes behind, so what has changed since is asked for at the AUR, in seconds.
const BEHIND: u64 = 60 * 60;
/// How long something is kept, in seconds, and as much of it in bytes: for one, and for all.
const KEPT: i64 = 30 * 24 * 60 * 60;
const LARGE: usize = 16 << 10;
const ALL: u64 = 4 << 20;

/// What a recipe says about them. It's known by whose it is, its version and when it was last changed.
#[derive(Clone, PartialEq, Debug)]
pub struct Origin { aur: String, pub base: String, version: String, changed: u64, time: i64, sources: Vec<String> }
impl Origin {
    pub fn new(f: &Found, i: &Info, o: &Options) -> Origin { Origin { aur: o.aur.clone(), base: f.base.clone(), version: f.version.clone(), changed: f.changed, time: now(), sources: i.projects() } }
    pub fn is_of(&self, f: &Found) -> bool { self.base == f.base && self.version == f.version && self.changed == f.changed }
    pub fn info(&self) -> Info { Info::of_projects(&self.base, &self.version, self.sources.clone()) }
    fn write(&self) -> String { Json::from([("aur", (&self.aur).into()), ("base", (&self.base).into()), ("version", (&self.version).into()), ("changed", self.changed.into()), ("time", (self.time as u64).into()), ("sources", self.sources.iter().map(Json::from).collect::<Vec<_>>().into())]).write() }
    fn read(l: &str) -> Option<Origin> {
        let j = Json::read(l)?;
        let sources = j.list("sources").iter().map(|s| if let Json::Text(s) = s { Some(s.clone()) } else { None }).collect::<Option<_>>()?;
        let o = Origin { aur: j.text("aur")?.into(), base: j.text("base")?.into(), version: j.text("version")?.into(), changed: j.number("changed")? as u64, time: j.number("time")? as i64, sources };
        (is_name(&o.base) && is_version(&o.version) && (0..KEPT).contains(&(now() - o.time))).then_some(o)
    }
}
/// What's known of this AUR's from before.
pub fn known(o: &Options) -> Vec<Origin> { let mut v = all(o); v.retain(|k| k.aur == o.aur); v }
fn all(o: &Options) -> Vec<Origin> { let v = read(&file(o)); if v.is_empty() { read(&lasting(o)) } else { v } }
fn read(f: &Path) -> Vec<Origin> {
    if !f.metadata().is_ok_and(|m| m.is_file() && m.len() <= ALL) { return vec![]; }
    fs::read(f).map(|b| String::from_utf8_lossy(&b).lines().filter_map(Origin::read).collect()).unwrap_or_default()
}
/// Remembers these too. If that can't be, they're just asked for again.
pub fn keep(new: Vec<Origin>, o: &Options) {
    if new.is_empty() { return; }
    let mut v = all(o);
    v.retain(|k| !new.iter().any(|n| n.base == k.base && n.aur == k.aur));
    v.extend(new.into_iter().filter(|n| n.sources.iter().map(String::len).sum::<usize>() <= LARGE));
    write(&file(o), &v).ok();
}
fn write(f: &Path, v: &[Origin]) -> io::Result<()> { replace(f, &v.iter().map(|n| n.write() + "\n").collect::<String>()) }
fn file(o: &Options) -> PathBuf { o.cache.join("recipes") }
fn lasting(o: &Options) -> PathBuf { o.notes.with_file_name("recipes") }
/// If [`Options::cache`] doesn't stay, but [`Options::notes`] do: puts what [`updates`](crate::updates) has remembered about recipes beside these. Whoever may write there has to do it, before anything is built.
pub fn remember(o: &Options) -> io::Result<()> { let v = read(&file(o)); if v.is_empty() || file(o) == lasting(o) { Ok(()) } else { write(&lasting(o), &v) } }

/// What the copy says about these, as far as it has them in just that state.
pub fn copied(v: &[&Found], ask: &Ask, end: Instant) -> Vec<Origin> {
    let v: Vec<&&Found> = v.iter().filter(|f| ask.o.aur == AUR && is_branch(&f.base) && (now() as u64).saturating_sub(f.changed) > BEHIND).collect();
    if v.is_empty() { return vec![]; }
    let got = fetched(v.iter().map(|f| branch(&f.base)).collect(), ask, end.min(Instant::now() + SOON)).unwrap_or_default();
    v.iter().filter_map(|f| Some(Origin::new(f, told(f, &got)?, ask.o))).collect()
}
/// What its own branch says, whatever others say about it.
fn told<'a>(f: &Found, got: &'a [(String, Info)]) -> Option<&'a Info> { got.iter().find(|g| g.0 == branch(&f.base)).map(|g| &g.1).filter(|i| i.base == f.base && i.version == f.version) }
fn branch(base: &str) -> String { format!("refs/heads/{base}") }
/// Git won't have the others as one, and then says nothing about any.
fn is_branch(base: &str) -> bool { !base.contains("..") && !base.ends_with('.') && !base.ends_with(".lock") }
fn fetched(mut all: Vec<String>, ask: &Ask, end: Instant) -> Option<Vec<(String, Info)>> {
    let room = Room::new(&ask.o.cache).ok()?;
    let (d, time) = (room.path(), || within(SOON, Some(end)));
    run(&mut git(d, &["init", "-q", "--bare", "--template=", "."]), ask.stop, Some(SOON), false, &mut |_| {}).ok().filter(|ok| *ok)?;
    // The recipes are small, and whatever else somebody has put there isn't needed.
    let fetch = |all: &[String]| {
        let mut out = vec![];
        let ok = run(far_git(d, &FAR).args(["fetch", "-q", "--depth=1", "--filter=blob:limit=256k", "--no-tags", "--no-write-fetch-head", "--no-auto-maintenance", "--", COPY]).args(all.iter().map(|b| format!("{b}:{b}"))), ask.stop, Some(time()), true, &mut |b| if out.len() < LARGE { out.extend_from_slice(b) });
        ok.ok().map(|ok| (ok, String::from_utf8_lossy(&out).into_owned()))
    };
    let (mut ok, out) = fetch(&all)?;
    // One that isn't there spoils it for all.
    if !ok && out.contains("find remote ref") {
        let there = String::from_utf8_lossy(&said(far_git(d, &FAR).args(["ls-remote", "-q", "--", COPY]).args(&all), ask.stop, time(), 1 << 20)?).into_owned();
        all.retain(|b| there.lines().any(|l| l.split_once('\t').is_some_and(|l| l.1 == b)));
        ok = !all.is_empty() && fetch(&all)?.0;
    }
    let v = ok.then(|| infos(d, &all.iter().map(|b| format!("{b}:.SRCINFO")).collect::<Vec<_>>(), ask.stop)).flatten()?;
    Some(all.into_iter().zip(v).filter_map(|(b, i)| Some((b, i?))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::tests::info;
    use crate::recipe::tests::found;
    /// Whatever the AUR may call something, git takes it for one, or it isn't asked for.
    #[test]
    fn each_is_a_branch() {
        for b in ["a", "a-git", "c++-git", "a@b", "@", "_a", "1.0.x_y", "lock", "a.locks", "a..b", "a.", "a.lock", ".."] {
            let git = std::process::Command::new("git").args(["check-ref-format", &format!("refs/heads/{b}")]).status().unwrap().success();
            assert_eq!((is_name(b) || b == "..", is_branch(b)), (true, git), "{b}");
        }
    }
    /// A branch only speaks for itself.
    #[test]
    fn nobody_speaks_for_others() {
        let says = |b: &str, i: &str, from: &str| (branch(b), info(i, &format!("\tsource = git+https://x.org/{from}")));
        let got = [says("evil-git", "a-git", "evil"), says("a-git", "a-git", "a"), says("b-git", "a-git", "b")];
        let of = |n: &str, v: &str| told(&found(n, v), &got).map(|i| i.sources());
        assert_eq!((of("a-git", "1-1"), of("a-git", "2-1")), (Some(vec!["git+https://x.org/a".to_owned()]), None));
        assert_eq!((of("evil-git", "1-1"), of("b-git", "1-1"), of("c-git", "1-1")), (None, None, None));
    }
    #[test]
    fn what_is_kept_is_read_back() {
        let t = tempfile::tempdir().unwrap();
        let o = Options::new(t.path().join("not there yet"));
        let (f, i) = (Found { changed: 7, ..found("a-git", "2-1") }, info("a-git", "\tsource = a::git+https://x.org/b.git\n\tsource = https://x.org/c.tar.gz\n\tsource = git+https://x.org/a#branch=\"d\"\n\tsource = svn+https://x.org/e"));
        let a = Origin::new(&f, &i, &o);
        assert_eq!((a.sources.len(), a.info().moving(), a.info().is_beyond()), (3, i.moving(), true));
        keep(vec![a.clone(), Origin::new(&found("b-git", "1-1"), &info("b-git", ""), &o)], &o);
        assert_eq!((known(&o)[0].clone(), known(&o).len()), (a.clone(), 2));
        // Another version, or changed without one.
        assert!(a.is_of(&f) && !a.is_of(&Found { version: "2-2".into(), ..f.clone() }) && !a.is_of(&Found { changed: 8, ..f.clone() }) && !a.is_of(&Found { base: "b-git".into(), ..f.clone() }));
        let new = Origin { version: "2-2".into(), ..a.clone() };
        keep(vec![new.clone(), Origin { base: "large-git".into(), sources: vec!["x".repeat(LARGE + 1)], ..a.clone() }], &o);
        assert_eq!(known(&o).iter().map(|k| (k.base.as_str(), k.version.as_str())).collect::<Vec<_>>(), [("b-git", "1-1"), ("a-git", "2-2")]);
        // Whatever is wrong with one, the others still count.
        let bad = [("a-git", "../x"), ("2-2", "2 2"), ("\"sources\":[", "\"sources\":[1,"), ("\"time\":", "\"time\":-"), ("\"time\":", "\"time\":9"), ("}", ""), ("{", "\0{")].map(|(a, b)| { let w = new.write().replacen(a, b, 1); assert_eq!(Origin::read(&w), None, "{w}"); w });
        assert_eq!(Origin::read(&Origin { time: now() - KEPT, ..new.clone() }.write()), None);
        fs::write(file(&o), [bad.join("\n").as_bytes(), b"\n\xff\xfe\n", new.write().as_bytes()].concat()).unwrap();
        assert_eq!(known(&o), std::slice::from_ref(&new));
        fs::write(file(&o), "x".repeat(ALL as usize + 1)).unwrap();
        assert_eq!(known(&o), []);
        keep(vec![new.clone()], &o);
        assert_eq!(known(&o), [new]);
        assert_eq!(fs::read_dir(&o.cache).unwrap().count(), 1);
        // Another AUR has its own.
        let two = Options { aur: "https://aur2.example.org".into(), ..o.clone() };
        assert_eq!(known(&two), []);
        let its = Origin::new(&f, &info("a-git", ""), &two);
        keep(vec![its.clone()], &two);
        assert_eq!((known(&two), known(&o)), (vec![its.clone()], vec![Origin { version: "2-2".into(), ..a.clone() }]));
        // One whose cache goes away.
        let other = Options { notes: o.notes.clone(), ..Options::new(t.path().join("room")) };
        assert_eq!(known(&other), known(&o));
        keep(vec![a.clone()], &other);
        assert_eq!((known(&other), known(&o)), (vec![a.clone()], vec![Origin { version: "2-2".into(), ..a.clone() }]));
        remember(&other).unwrap();
        remember(&o).unwrap();
        assert_eq!((known(&o), known(&two)), (vec![a], vec![its]));
    }
}
