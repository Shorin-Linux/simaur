//! Recipes, all of them as they are in their repository at one state. Nothing in here runs any of one: git only fetches it, and for what it needs only the text of its .SRCINFO counts. So this may be done before anybody has decided about it.
//!
//! VAUR has looked through many of them. What it has found harmless is taken from there, in just the state it has looked at. Everything else comes from the AUR, and so does that if VAUR can't hand it out.

use std::collections::HashMap;
use std::fs::{self, File as Open};
use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::check::{is_name, is_version};
use crate::history::History;
use crate::info::{Info, finds_version};
use crate::json::Json;
use crate::process::{Room, command, run, said};
use crate::vaur::{VAUR, Verdict, judged};
use crate::versions::{compare, fits, wish};
use crate::web::{self, Miss, escape};
use crate::{Fail, Options, each};

pub const AUR: &str = "https://aur.archlinux.org";
/// More than any recipe has: how many files, how large one is and all of them together, and how deep they are in folders.
const FILES: usize = 512;
const LARGE: usize = 4 << 20;
const ALL: usize = 32 << 20;
const DEEP: usize = 4;
/// How long a server may take for a repository, and git for one that's here.
const LONG: Duration = Duration::from_secs(120);
const LATE: Duration = Duration::from_secs(5);
const HERE: Duration = Duration::from_secs(20);
/// As many names go into one question.
const NAMES: usize = 50;
/// As many that provide the same are looked at.
const SAME: usize = 8;

/// One of its files, by where it is in there.
#[derive(Clone, PartialEq, Debug)]
pub struct File { pub path: String, pub bytes: Vec<u8>, /** It's a program. */ pub runs: bool }
#[derive(Clone, PartialEq, Debug)]
pub struct Recipe { pub base: String, pub info: Info, /** The repository it's from, and its state there. */ pub url: String, pub commit: String, pub verdict: Verdict, pub files: Vec<File>, /** What it was before, if that was asked for. */ pub history: Option<History>, /** All the AUR says about the package, if its history was asked for. */ pub about: Option<Json> }
impl Recipe {
    pub fn new(files: Vec<File>, url: String, commit: String, verdict: Verdict) -> Option<Recipe> {
        let info = Info::read(&String::from_utf8_lossy(&files.iter().find(|f| f.path == ".SRCINFO")?.bytes))?;
        files.iter().find(|f| f.path == "PKGBUILD")?;
        Some(Recipe { base: info.base.clone(), info, url, commit, verdict, files, history: None, about: None })
    }
    pub fn pkgbuild(&self) -> String { self.files.iter().find(|f| f.path == "PKGBUILD").map_or_else(String::new, |f| String::from_utf8_lossy(&f.bytes).into_owned()) }
    /// Whether it's made from the last state of a project, and which version that is only shows once it's built.
    pub fn is_moving(&self) -> bool { !self.info.moving().is_empty() && finds_version(&self.pkgbuild()) }
    /// Puts its files into that folder.
    pub fn write(&self, d: &Path) -> std::io::Result<()> {
        for f in &self.files {
            let p = d.join(&f.path);
            if let Some(d) = p.parent() { fs::create_dir_all(d)?; }
            fs::write(&p, &f.bytes)?;
            if f.runs { fs::set_permissions(&p, fs::Permissions::from_mode(0o755))?; }
        }
        Ok(())
    }
}
pub fn is_file_name(s: &str) -> bool { !s.is_empty() && s.len() < 200 && !s.starts_with('-') && s != "." && s != ".." && !s.contains(['/', '\\']) && !s.chars().any(char::is_control) }
/// Whether that can be the path of a recipe's file.
pub fn is_path(p: &str) -> bool { p.split('/').count() <= DEEP && p.split('/').all(is_file_name) }
pub fn is_commit(s: &str) -> bool { matches!(s.len(), 40 | 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }
/// Reads these files of a recipe from a folder, if they're all that's in there. None if there's something no recipe has.
pub fn read(d: &Path) -> Option<Vec<File>> {
    fn within(d: &Path, at: &str, v: &mut Vec<File>, all: &mut usize) -> Option<()> {
        let mut names: Vec<_> = fs::read_dir(d).ok()?.map(|e| Some(e.ok()?.file_name().to_str()?.to_owned())).collect::<Option<_>>()?;
        names.sort();
        for n in names {
            let (p, path) = (d.join(&n), if at.is_empty() { n } else { format!("{at}/{n}") });
            if !is_path(&path) || v.len() >= FILES { return None; }
            if p.symlink_metadata().ok()?.is_dir() { within(&p, &path, v, all)?; continue; }
            // Neither a link nor something that never ends.
            let f = Open::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&p).ok()?;
            let m = f.metadata().ok().filter(|m| m.is_file())?;
            let mut bytes = vec![];
            f.take(LARGE as u64 + 1).read_to_end(&mut bytes).ok()?;
            *all += bytes.len();
            if bytes.len() > LARGE || *all > ALL { return None; }
            v.push(File { path, bytes, runs: m.permissions().mode() & 0o100 != 0 });
        }
        Some(())
    }
    let mut v = vec![];
    within(d, "", &mut v, &mut 0)?;
    v.sort_by(|a, b| a.path.cmp(&b.path));
    Some(v)
}

/// Whether an AUR can be there, which is only asked over https.
pub fn is_address(s: &str) -> bool { s.strip_prefix("https://").is_some_and(|r| !r.is_empty() && !r.starts_with('/')) && !s.ends_with('/') && s.len() < 1000 && s.bytes().all(|b| b.is_ascii_graphic() && !b"\"'<>\\^`{|}?#@".contains(&b)) }
/// Where a package's recipe is, and what's known about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Found { pub name: String, pub base: String, pub version: String, pub provides: Vec<String>, pub votes: u64, pub verdict: Verdict, /** VAUR's, and the state that was looked at. */ pub commit: Option<String>, /** The AUR's whole answer. */ pub about: Option<Json> }
impl Found {
    fn serves(&self, dep: &str) -> bool { fits(&self.name, &self.version, &self.provides, dep) }
    fn read(j: &Json, verdict: Verdict, commit: Option<String>) -> Option<Found> {
        let (name, version) = (j.text("Name")?, j.text("Version")?);
        let base = j.text("PackageBase").unwrap_or(name);
        let provides = j.list("Provides").iter().filter_map(|p| if let Json::Text(t) = p { Some(t.clone()) } else { None }).collect();
        (is_name(name) && is_name(base) && is_version(version)).then(|| Found { name: name.into(), base: base.into(), version: version.into(), provides, votes: j.number("NumVotes").unwrap_or(0.0) as u64, verdict, commit, about: None })
    }
}
/// What the AUR has of that name, and VAUR if that has found it harmless.
struct Both { aur: Option<Found>, vaur: Option<Found>, verdict: Verdict, /** VAUR didn't answer as it should. */ failed: bool }
impl Both {
    fn of(name: &str, aur: Option<Found>, said: Option<Result<Json, Miss>>) -> Both {
        let (verdict, vaur, failed) = match said.map(|a| a.and_then(|j| Ok((judged(&j)?, j)))) {
            // It has to be the same one.
            Some(Ok(((Verdict::Safe, commit), j))) => match Found::read(&j, Verdict::Safe, commit).filter(|f| f.name == name && aur.as_ref().is_none_or(|a| a.base == f.base)) { Some(f) => (Verdict::New, Some(f), false), None => (Verdict::Unknown, None, false) },
            Some(Ok(((v, _), _))) => (v, None, false),
            Some(Err(Miss::Gone)) => (Verdict::New, None, false),
            Some(Err(_)) => (Verdict::Unknown, None, true),
            None => (Verdict::Unknown, None, false),
        };
        Both { aur, vaur, verdict, failed }
    }
    /// The one to take, if it's what's needed. What VAUR has may be too old for that.
    fn pick(&self, need: &str) -> Option<Found> { let fits = |f: &&Found| f.serves(need); self.vaur.as_ref().filter(fits).map(|f| Found { about: self.aur.as_ref().and_then(|a| a.about.clone()), ..f.clone() }).or_else(|| self.aur.as_ref().filter(fits).map(|f| Found { verdict: self.verdict.clone(), ..f.clone() })) }
}
/// What has been found out so far: what there is by a name, who provides something, the recipes, by their bases, and whether the projects of installed ones have changed.
#[derive(Default)]
pub struct Known { pub moved: HashMap<String, bool>, names: HashMap<String, Both>, provide: HashMap<String, Vec<u8>>, recipes: HashMap<String, Result<Recipe, Fail>> }
/// Who asks, and where. Nothing is asked for twice.
pub struct Ask<'a> { pub o: &'a Options, pub room: &'a Room, pub stop: &'a AtomicBool, known: Mutex<Known>, /** Nobody is asked, and there's no more than what's known. */ alone: bool }
impl<'a> Ask<'a> {
    pub fn new(o: &'a Options, room: &'a Room, stop: &'a AtomicBool) -> Result<Self, Fail> { if is_address(&o.aur) { Ok(Ask { o, room, stop, known: Mutex::default(), alone: false }) } else { Err(Fail::Server(o.aur.clone())) } }
    /// With only these recipes.
    pub fn alone<'r>(o: &'a Options, room: &'a Room, stop: &'a AtomicBool, v: impl Iterator<Item = &'r Recipe>) -> Self {
        let mut k = Known::default();
        for r in v {
            for n in r.info.packages() { k.names.insert(n.into(), Both { aur: Some(Found { name: n.into(), base: r.base.clone(), version: r.info.version.clone(), provides: r.info.of(n, "provides"), votes: 0, verdict: r.verdict.clone(), commit: None, about: None }), vaur: None, verdict: r.verdict.clone(), failed: false }); }
            k.recipes.insert(r.base.clone(), Ok(r.clone()));
        }
        Ask { o, room, stop, known: Mutex::new(k), alone: true }
    }
    pub fn known(&self) -> MutexGuard<'_, Known> { self.known.lock().unwrap_or_else(|e| e.into_inner()) }
    fn is_stopped(&self) -> bool { self.stop.load(Relaxed) }
    fn missed(&self, m: Miss, who: &str) -> Fail { if self.is_stopped() { Fail::Stopped } else if m == Miss::Down { Fail::Offline } else { Fail::Server(who.trim_start_matches("https://").into()) } }
    /// Those of these packages that there are, each by the state to take. `need` is what each has to be, which is its name at least.
    pub fn look(&self, needs: &[(String, String)]) -> Result<HashMap<String, Found>, Fail> {
        let new: Vec<&str> = { let k = self.known(); needs.iter().map(|n| n.0.as_str()).filter(|n| !self.alone && is_name(n) && !k.names.contains_key(*n)).collect() };
        let miss = self.ask(&new);
        let (k, mut out) = (self.known(), HashMap::new());
        for (name, need) in needs {
            match k.names.get(name).and_then(|b| b.pick(need)) {
                Some(f) => { out.insert(name.clone(), f); }
                // Without the AUR it can't be told whether there's one.
                None => if let Some(m) = miss && new.contains(&name.as_str()) { return Err(self.missed(m, &self.o.aur)); }
            }
        }
        Ok(out)
    }
    /// Asks both about these. What went wrong with the AUR comes back.
    fn ask(&self, v: &[&str]) -> Option<Miss> {
        if v.is_empty() { return None; }
        let urls: Vec<String> = v.chunks(NAMES).map(|c| format!("{}/rpc/v5/info?{}", self.o.aur, c.iter().map(|n| format!("arg[]={}", escape(n))).collect::<Vec<_>>().join("&"))).collect();
        let (off, p) = (AtomicBool::new(false), &self.o.patience);
        let (aur, vaur) = std::thread::scope(|s| {
            let vaur = (self.o.vaur && p.asks()).then(|| s.spawn(|| web::get(&v.iter().map(|n| format!("{VAUR}/api/packages/{}", escape(n))).collect::<Vec<_>>(), self.room, &off)));
            let begun = Instant::now();
            let aur = web::get(&urls, self.room, self.stop);
            // If the AUR hasn't been reached for so long, VAUR has had its time as well.
            let late = aur.iter().any(Result::is_err) && begun.elapsed() > LATE;
            (aur, vaur.and_then(|t| p.until(t, &off, &|| late || self.is_stopped())).unwrap_or_default())
        });
        let read = |b: &Vec<u8>| Json::read(&String::from_utf8_lossy(b)).ok_or(Miss::Server);
        let (mut theirs, mut miss): (HashMap<String, Found>, _) = (HashMap::new(), None);
        for a in &aur {
            match a.as_ref().map_err(|m| *m).and_then(read).and_then(|j| if j.get("results").is_none() || j.text("type") == Some("error") { Err(Miss::Server) } else { Ok(j) }) {
                Ok(j) => theirs.extend(j.list("results").iter().filter_map(|r| Found::read(r, Verdict::Unknown, None).map(|f| Found { about: self.o.history.then(|| r.clone()), ..f })).map(|f| (f.name.clone(), f))),
                Err(m) => miss = Some(m),
            }
        }
        let mut k = self.known();
        for (n, name) in v.iter().enumerate() {
            let b = Both::of(name, theirs.remove(*name), vaur.get(n).map(|a| a.as_ref().map_err(|m| *m).and_then(read)));
            if b.failed { p.no_answer(); }
            if miss.is_none() || b.vaur.is_some() { k.names.insert((*name).into(), b); }
        }
        miss
    }
    /// The one called like what's needed, or else all that provide it: first those that are preferred, and then those with the most votes.
    pub fn find(&self, deps: &[String]) -> Result<Vec<Vec<Found>>, Fail> {
        let by = self.look(&deps.iter().map(|d| (wish(d).0.to_owned(), d.clone())).collect::<Vec<_>>())?;
        let mut out: Vec<Vec<Found>> = deps.iter().map(|d| by.get(wish(d).0).cloned().into_iter().collect()).collect();
        let rest: Vec<usize> = (0..deps.len()).filter(|n| out[*n].is_empty()).collect();
        let new: Vec<&str> = { let k = self.known(); rest.iter().map(|n| wish(&deps[*n]).0).filter(|n| !self.alone && !k.provide.contains_key(*n)).collect() };
        let answers = web::get(&new.iter().map(|n| format!("{}/rpc/v5/search/{}?by=provides", self.o.aur, escape(n))).collect::<Vec<_>>(), self.room, self.stop);
        for (n, a) in new.into_iter().zip(answers) { let b = a.map_err(|m| self.missed(m, &self.o.aur))?; self.known().provide.insert(n.into(), b); }
        for n in rest {
            let names = { let k = self.known(); if self.alone { let mut v: Vec<String> = k.names.keys().cloned().collect(); v.sort(); v } else { k.provide.get(wish(&deps[n]).0).map(|b| providers(b, &self.o.prefer)).unwrap_or_default() } };
            let mut found = self.look(&names.iter().map(|p| (p.clone(), deps[n].clone())).collect::<Vec<_>>())?;
            out[n] = names.iter().filter_map(|p| found.remove(p)).collect();
        }
        Ok(out)
    }

    /// Fetches the recipes of all these, several at once.
    pub fn fetch(&self, v: &[Found]) -> Vec<Result<Recipe, Fail>> {
        each(v, &|f| {
            if let Some(r) = self.known().recipes.get(&f.base) { return r.clone(); }
            let r = self.one(f);
            self.known().recipes.insert(f.base.clone(), r.clone());
            r
        })
    }
    /// From VAUR if it has found it harmless and hands it out in time. Otherwise it's the AUR's, about which nothing is known then.
    fn one(&self, f: &Found) -> Result<Recipe, Fail> {
        if f.commit.is_none() { return self.take(f, self.stop); }
        let plain = Found { commit: None, verdict: Verdict::Unknown, ..f.clone() };
        self.o.patience.or_else(self.stop, &|stop| self.take(f, stop), &|stop| self.take(&plain, stop))
    }
    fn take(&self, f: &Found, stop: &AtomicBool) -> Result<Recipe, Fail> {
        let room = Room::new(&self.o.cache)?;
        let d = room.path();
        // Nothing of git's own settings counts, no hook runs, and nothing is unpacked.
        if !git(d, &["init", "-q", "--bare", "--template=", "r.git"]).status()?.success() { return Err(Fail::Other("git init".into())); }
        let url = format!("{}/{}.git", if f.commit.is_some() { VAUR } else { &self.o.aur }, f.base);
        let fetch = ["-c", "protocol.allow=never", "-c", "protocol.https.allow=always", "-c", "http.followRedirects=false", "-c", "http.lowSpeedLimit=256", "-c", if f.commit.is_some() { "http.lowSpeedTime=5" } else { "http.lowSpeedTime=30" }, "-c", "http.userAgent=simaur", "-c", "credential.helper=", "fetch", "-q", "--no-tags", "--no-recurse-submodules", "--no-write-fetch-head", "--no-auto-maintenance"];
        let once = |how: &[&str]| -> std::io::Result<Option<String>> {
            let mut out = vec![];
            let ok = run(git(&d.join("r.git"), &fetch).args(how).args(["--", &url, "HEAD:refs/heads/simaur"]), stop, Some(LONG), true, &mut |b| if out.len() < LARGE { out.extend_from_slice(b) })?;
            Ok((!ok).then(|| String::from_utf8_lossy(&out).into_owned()))
        };
        // VAUR can't do that, and the state that was looked at may not be the last one.
        let mut bad = once(if f.commit.is_none() && !self.o.history { &["--depth=1"] } else { &[] })?;
        // Nor can others that only have files.
        if bad.as_ref().is_some_and(|b| b.contains("shallow")) { bad = once(&[])?; }
        if let Some(out) = bad {
            return Err(if out.contains("No space left on device") || out.contains("Disk quota exceeded") { Fail::Space } else if out.contains("find remote ref") || out.contains("/' not found") { Fail::Missing(vec![f.name.clone()]) } else { self.missed(if out.contains("Could not resolve") || out.contains("Failed to connect") || out.contains("Couldn't connect") { Miss::Down } else { Miss::Server }, &url) });
        }
        let at = f.commit.as_deref().unwrap_or("refs/heads/simaur");
        let bad = || Fail::Recipe(f.base.clone());
        let commit = said(&mut git(&d.join("r.git"), &["rev-parse", "--verify", "-q", "--end-of-options", at]), stop, HERE, 100).map(|b| String::from_utf8_lossy(&b).trim().to_owned()).filter(|c| is_commit(c)).ok_or_else(bad)?;
        let files = files(&d.join("r.git"), &commit, stop).ok_or_else(bad)?;
        let r = Recipe::new(files, url, commit, f.verdict.clone()).filter(|r| r.base == f.base && r.info.packages().any(|n| n == f.name)).ok_or_else(bad)?;
        Ok(if self.o.history { Recipe { history: Some(History::read(&d.join("r.git"), &r.commit, &r.info, stop)), about: f.about.clone(), ..r } } else { r })
    }
}
/// The names of those that provide something, the one with the most votes first but for those that are preferred.
fn providers(b: &[u8], prefer: &[String]) -> Vec<String> {
    let Some(j) = Json::read(&String::from_utf8_lossy(b)) else { return vec![] };
    let mut v: Vec<(f64, &str)> = j.list("results").iter().filter_map(|r| Some((r.number("NumVotes").unwrap_or(0.0), r.text("Name").filter(|n| is_name(n))?))).collect();
    let last = |n: &str| !prefer.iter().any(|p| p == n);
    v.sort_by(|a, b| last(a.1).cmp(&last(b.1)).then(b.0.total_cmp(&a.0)));
    v.into_iter().map(|v| v.1.to_owned()).take(SAME).collect()
}

/// git in that folder, without anything the user has set.
pub fn git(d: &Path, args: &[&str]) -> Command {
    let mut c = command("/usr/bin/git");
    c.envs([("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_TERMINAL_PROMPT", "0")]).arg("-C").arg(d).args(["-c", "core.hooksPath=/dev/null", "--no-replace-objects", "--literal-pathspecs"]).args(args);
    c
}
/// All files of one state. None if there's something among them that no recipe has.
fn files(d: &Path, at: &str, stop: &AtomicBool) -> Option<Vec<File>> {
    let list = said(&mut git(d, &["ls-tree", "-r", "-l", "-z", "--full-tree", at]), stop, HERE, 1 << 20)?;
    let (mut v, mut want) = (vec![], String::new());
    for e in list.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        let (head, path) = std::str::from_utf8(e).ok()?.split_once('\t')?;
        let [mode, kind, id, size] = head.split_ascii_whitespace().collect::<Vec<_>>()[..] else { return None };
        // A link leads to somewhere, and another repository isn't part of this one. Nobody needs either to build something.
        if kind != "blob" || !matches!(mode, "100644" | "100755") { continue; }
        if !is_commit(id) || !is_path(path) { return None; }
        v.push((path.to_owned(), size.parse::<usize>().ok().filter(|n| *n <= LARGE)?, mode == "100755"));
        want += &format!("{id}\n");
    }
    let all: usize = v.iter().map(|f| f.1).sum();
    if v.is_empty() || v.len() > FILES || all > ALL { return None; }
    fs::write(d.join("want"), want).ok()?;
    let b = said(git(d, &["cat-file", "--batch"]).stdin(Open::open(d.join("want")).ok()?), stop, HERE, all + v.len() * 100)?;
    let mut rest = &b[..];
    let mut v = v.into_iter().map(|(path, n, runs)| {
        let i = rest.iter().position(|b| *b == b'\n')?;
        if !std::str::from_utf8(&rest[..i]).ok()?.ends_with(&format!(" blob {n}")) || rest.len() < i + n + 2 { return None; }
        let bytes = rest[i + 1..=i + n].to_vec();
        rest = &rest[i + n + 2..];
        Some(File { path, bytes, runs })
    }).collect::<Option<Vec<_>>>()?;
    v.sort_by(|a, b| a.path.cmp(&b.path));
    Some(v)
}
/// Whether an installed one is older than that.
pub fn is_behind(have: &str, new: &str) -> bool { compare(have, new).is_lt() }

#[cfg(test)]
pub mod tests {
    use super::*;
    /// One with these in its .SRCINFO, after what each has to have.
    pub fn recipe(name: &str, more: &str) -> Recipe { made(&format!("pkgbase = {name}\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n{more}\n\npkgname = {name}\n"), "package() { :; }\n") }
    pub fn made(info: &str, pkgbuild: &str) -> Recipe { let f = |p: &str, b: &str| File { path: p.into(), bytes: b.into(), runs: false }; Recipe::new(vec![f(".SRCINFO", info), f("PKGBUILD", pkgbuild)], format!("{AUR}/x.git"), "a1".repeat(20), Verdict::Safe).unwrap() }

    #[test]
    fn what_the_servers_say() {
        let j = |s: &str| Json::read(s).unwrap();
        let f = Found::read(&j(r#"{"Name":"a","PackageBase":"b","Version":"1-1","Provides":["lib.so=1"],"NumVotes":3}"#), Verdict::New, None).unwrap();
        assert_eq!((f.base.as_str(), f.votes, f.serves("lib.so=1"), f.serves("a>1")), ("b", 3, true, false));
        for no in [r#"{"Name":"-x","Version":"1-1"}"#, r#"{"Name":"x","PackageBase":"../x","Version":"1-1"}"#, r#"{"Name":"x","Version":"1 1"}"#, "[]"] { assert_eq!(Found::read(&j(no), Verdict::New, None), None, "{no}"); }
        let v = br#"{"results":[{"Name":"a","NumVotes":2},{"Name":"b","NumVotes":30},{"Name":"-bad","NumVotes":99},{"Name":"c","NumVotes":7}]}"#;
        assert_eq!((providers(v, &[]).join(" "), providers(v, &["a".into(), "-bad".into(), "x".into()]).join(" ")), ("b c a".into(), "a b c".into()));
        assert!(providers(b"<html>", &[]).is_empty() && is_commit(&"a1".repeat(20)) && !is_commit("HEAD") && !is_commit(&"A1".repeat(20)));
    }
    #[test]
    fn where_it_can_be() {
        assert!([AUR, "https://a.org:8443/b/c", "https://[::1]/aur"].into_iter().all(is_address));
        for no in ["", "http://a.org", "https://", "https:///x", "https://a.org/", "https://u:p@a.org", "https://a.org/?x", "https://a.org/#x", "ftp://a", "https://a b", "/https://a", "file:///x"] { assert!(!is_address(no), "{no}"); }
    }
    #[test]
    fn what_both_say() {
        let of = |name: &str, aur: Option<&str>, vaur: Option<Result<&str, Miss>>, need: &str| {
            let b = Both::of(name, aur.map(|v| Found::read(&Json::read(&format!(r#"{{"Name":"{name}","PackageBase":"a","Version":"{v}"}}"#)).unwrap(), Verdict::Unknown, None).unwrap()), vaur.map(|v| v.and_then(|s| Json::read(&s.replace("COMMIT", &"a1".repeat(20))).ok_or(Miss::Server))));
            (b.failed, b.pick(need).map(|f| format!("{} {:?}{}", f.version, f.verdict, if f.commit.is_some() { " there" } else { "" })).unwrap_or_default())
        };
        let safe = r#"{"Status":"safe","Name":"a","PackageBase":"a","Version":"1-1","Commit":"COMMIT"}"#;
        assert_eq!(of("a", Some("2-1"), Some(Ok(safe)), "a"), (false, "1-1 Safe there".into()));
        // Too old, and all that the AUR hasn't.
        assert_eq!((of("a", Some("2-1"), Some(Ok(safe)), "a>=2"), of("a", None, Some(Ok(safe)), "a"), of("a", None, Some(Ok(safe)), "a>=2")), ((false, "2-1 New".into()), (false, "1-1 Safe there".into()), (false, String::new())));
        assert_eq!((of("a", Some("2-1"), Some(Err(Miss::Gone)), "a"), of("a", Some("2-1"), Some(Ok(r#"{"Status":"unsafe","Score":3}"#)), "a")), ((false, "2-1 New".into()), (false, "2-1 Unsafe { danger: 3, why: \"\" }".into())));
        // Whatever isn't an answer is never taken for one.
        for (no, failed) in [(None, false), (Some(Err(Miss::Down)), true), (Some(Err(Miss::Server)), true), (Some(Ok("<html>")), true), (Some(Ok("{}")), true), (Some(Ok(&safe[..40])), true)] { assert_eq!(of("a", Some("2-1"), no, "a"), (failed, "2-1 Unknown".into()), "{no:?}"); }
        for (a, b) in [(r#""PackageBase":"a""#, r#""PackageBase":"b""#), (r#""Name":"a""#, r#""Name":"b""#), ("COMMIT", "HEAD"), ("1-1", "1 1")] { assert_eq!(of("a", Some("2-1"), Some(Ok(&safe.replace(a, b))), "a"), (false, "2-1 Unknown".into()), "{b}"); }
    }
    /// A repository made here, with things in it that no recipe has, and the same in a folder.
    #[test]
    fn only_plain_files_are_read() {
        let (t, stop) = (tempfile::tempdir().unwrap(), AtomicBool::new(false));
        let d = t.path();
        fs::create_dir(d.join("w")).unwrap();
        let sh = |s: &str| { let o = Command::new("sh").args(["-ec", s]).current_dir(d.join("w")).env("HOME", d).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)); };
        let commit = "git add -A && git -c user.name=x -c user.email=x@x commit -qm x && rm -rf ../r.git && git clone -q --bare . ../r.git";
        let plain = || { let r = d.join("plain"); if r.exists() { fs::remove_dir_all(&r).unwrap(); } sh("cp -a . ../plain && rm -rf ../plain/.git"); read(&r) };
        sh(&format!("git init -q . && mkdir -p keys/pgp && printf 'a\\nb' > PKGBUILD && printf '\\000\\001' > keys/pgp/k.asc && : > none && printf x > 'with space' && chmod +x PKGBUILD && {commit}"));
        let v = files(&d.join("r.git"), "HEAD", &stop).unwrap();
        assert_eq!(v.iter().map(|f| (f.path.as_str(), f.bytes.as_slice(), f.runs)).collect::<Vec<_>>(), [("PKGBUILD", b"a\nb".as_slice(), true), ("keys/pgp/k.asc", b"\0\x01", false), ("none", b"", false), ("with space", b"x", false)]);
        assert_eq!(plain(), Some(v.clone()));
        assert!(files(&d.join("r.git"), &"0".repeat(40), &stop).is_none());
        // Whatever a link leads to isn't a part of it.
        sh(&format!("ln -s /etc/passwd link && {commit}"));
        assert_eq!((files(&d.join("r.git"), "HEAD", &stop), plain()), (Some(v), None));
        for odd in ["rm link; mkdir -p a/b/c/d && : > a/b/c/d/e", "rm -rf a && : > \"$(printf 'x\\ny')\"", "rm -f x* && : > -rf", "rm -f ./-rf && head -c 5000000 /dev/zero > large"] { sh(&format!("{odd} && {commit}")); assert!(files(&d.join("r.git"), "HEAD", &stop).is_none() && plain().is_none(), "{odd}"); }
        sh("rm large; mkfifo pipe");
        assert!(plain().is_none());
    }
    #[test]
    fn it_needs_both() {
        let f = |p: &str, b: &str| File { path: p.into(), bytes: b.into(), runs: false };
        let of = |v| Recipe::new(v, String::new(), String::new(), Verdict::New);
        assert!(of(vec![f("PKGBUILD", "")]).is_none() && of(vec![f(".SRCINFO", "pkgbase = a\npkgver = 1\npkgrel = 1\npkgname = a")]).is_none() && of(vec![f(".SRCINFO", ""), f("PKGBUILD", "")]).is_none());
        let git = made("pkgbase = a\n\tpkgver = 1\n\tpkgrel = 1\n\tsource = git+https://a.org/a\npkgname = a\n", "pkgver() { :; }");
        assert!(git.is_moving() && !recipe("a", "\tsource = git+https://a.org/a").is_moving());
    }
}
