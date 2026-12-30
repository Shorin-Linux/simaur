//! Recipes, all of them as they are in their repository at one state. Nothing in here runs any of one: git only fetches it, and for what it needs only the text of its .SRCINFO counts. So this may be done before anybody has decided about it.
//!
//! VAUR has looked through many of them. What it has is taken from there, in just the state it has looked at. Everything else comes from the AUR.

use std::collections::HashMap;
use std::fs::{self, File as Open};
use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::check::{is_name, is_version};
use crate::info::{Info, finds_version};
use crate::json::Json;
use crate::process::{Room, command, run, said};
use crate::versions::{compare, fits, wish};
use crate::web::{self, Miss, escape};
use crate::{Fail, Options, each, pacman};

pub const AUR: &str = "https://aur.archlinux.org";
pub const VAUR: &str = "https://vaur.butterfly.so";
/// More than any recipe has: how many files, how large one is and all of them together, and how deep they are in folders.
const FILES: usize = 512;
const LARGE: usize = 4 << 20;
const ALL: usize = 32 << 20;
const DEEP: usize = 4;
/// How long a server may take for a repository, and git for one that's here.
const LONG: Duration = Duration::from_secs(120);
const HERE: Duration = Duration::from_secs(20);
/// As many names go into one question.
const NAMES: usize = 50;
/// As many that provide the same are looked at.
const SAME: usize = 8;

/// What VAUR says about a recipe.
#[derive(Clone, PartialEq, Debug)]
pub enum Verdict {
    /** It was looked through in just this state, and is harmless. */ Safe,
    /** It was looked through and isn't: how much of a danger it is, from 1 to 10, and why. */ Unsafe { danger: u8, why: String },
    /** Nobody has looked through it, or only through an older state that won't do. */ New,
    /** VAUR couldn't be asked, or wasn't to be. */ Unknown,
}
/// One of its files, by where it is in there.
#[derive(Clone, PartialEq, Debug)]
pub struct File { pub path: String, pub bytes: Vec<u8>, /** It's a program. */ pub runs: bool }
#[derive(Clone, PartialEq, Debug)]
pub struct Recipe { pub base: String, pub info: Info, /** The repository it's from, and its state there. */ pub url: String, pub commit: String, pub verdict: Verdict, pub files: Vec<File> }
impl Recipe {
    pub fn new(files: Vec<File>, url: String, commit: String, verdict: Verdict) -> Option<Recipe> {
        let info = Info::read(&String::from_utf8_lossy(&files.iter().find(|f| f.path == ".SRCINFO")?.bytes))?;
        files.iter().find(|f| f.path == "PKGBUILD")?;
        Some(Recipe { base: info.base.clone(), info, url, commit, verdict, files })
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

/// Where a package's recipe is, and what's known about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Found { pub name: String, pub base: String, pub version: String, pub provides: Vec<String>, pub votes: u64, pub verdict: Verdict, /** VAUR's, and the state that was looked at. */ pub commit: Option<String> }
impl Found {
    fn serves(&self, dep: &str) -> bool { fits(&self.name, &self.version, &self.provides, dep) }
    fn read(j: &Json, verdict: Verdict, commit: Option<String>) -> Option<Found> {
        let (name, version) = (j.text("Name")?, j.text("Version")?);
        let base = j.text("PackageBase").unwrap_or(name);
        let provides = j.list("Provides").iter().filter_map(|p| if let Json::Text(t) = p { Some(t.clone()) } else { None }).collect();
        (is_name(name) && is_name(base) && is_version(version)).then(|| Found { name: name.into(), base: base.into(), version: version.into(), provides, votes: j.number("NumVotes").unwrap_or(0.0) as u64, verdict, commit })
    }
}
/// Who asks, and where.
pub struct Ask<'a> { pub o: &'a Options, pub room: &'a Room, pub stop: &'a AtomicBool }
impl Ask<'_> {
    fn missed(&self, m: Miss, who: &str) -> Fail { if self.stop.load(std::sync::atomic::Ordering::Relaxed) { Fail::Stopped } else if m == Miss::Down { Fail::Offline } else { Fail::Server(who.trim_start_matches("https://").into()) } }
    /// Those of these packages that there are, each by the state to take. `need` is what each has to be, which is its name at least.
    pub fn look(&self, needs: &[(String, String)]) -> Result<HashMap<String, Found>, Fail> {
        let v: Vec<&(String, String)> = needs.iter().filter(|n| is_name(&n.0)).collect();
        let mut urls: Vec<String> = v.chunks(NAMES).map(|c| format!("{AUR}/rpc/v5/info?{}", c.iter().map(|n| format!("arg[]={}", escape(&n.0))).collect::<Vec<_>>().join("&"))).collect();
        let whole = urls.len();
        if self.o.vaur { urls.extend(v.iter().map(|n| format!("{VAUR}/api/packages/{}", escape(&n.0)))); }
        let answers = web::get(&urls, self.room, self.stop);
        let (aur, vaur) = answers.split_at(whole);
        let read = |b: &Vec<u8>| Json::read(&String::from_utf8_lossy(b)).ok_or(Miss::Server);
        let mut theirs: HashMap<String, Found> = HashMap::new();
        let mut miss = None;
        for a in aur {
            match a.as_ref().map_err(|m| *m).and_then(read).and_then(|j| if j.get("results").is_none() || j.text("type") == Some("error") { Err(Miss::Server) } else { Ok(j) }) {
                Ok(j) => theirs.extend(j.list("results").iter().filter_map(|r| Found::read(r, Verdict::Unknown, None)).map(|f| (f.name.clone(), f))),
                Err(m) => miss = Some(m),
            }
        }
        let mut out = HashMap::new();
        for (n, (name, need)) in v.into_iter().enumerate() {
            let said = vaur.get(n).map(|a| a.as_ref().map_err(|m| *m).and_then(read));
            let verdict = match said {
                Some(Ok(j)) => match j.text("Status") {
                    Some("safe") => match Found::read(&j, Verdict::Safe, j.text("Commit").filter(|c| is_commit(c)).map(str::to_owned)) {
                        Some(f) if f.commit.is_some() && f.name == *name && f.serves(need) => { out.insert(name.clone(), f); continue; }
                        _ => Verdict::New,
                    },
                    Some("unsafe") => { let (danger, why) = judged(&j); Verdict::Unsafe { danger, why } }
                    _ => Verdict::New,
                },
                Some(Err(Miss::Gone)) => Verdict::New,
                _ => Verdict::Unknown,
            };
            // Without the AUR it can't be told whether there's one.
            if let Some(m) = miss { return Err(self.missed(m, AUR)); }
            if let Some(f) = theirs.get(name).filter(|f| f.serves(need)) { out.insert(name.clone(), Found { verdict, ..f.clone() }); }
        }
        Ok(out)
    }
    /// The one called like what's needed, or else the one with the most votes that provides it.
    pub fn find(&self, deps: &[String]) -> Result<Vec<Option<Found>>, Fail> {
        let by = self.look(&deps.iter().map(|d| (wish(d).0.to_owned(), d.clone())).collect::<Vec<_>>())?;
        let mut out: Vec<Option<Found>> = deps.iter().map(|d| by.get(wish(d).0).filter(|f| f.serves(d)).cloned()).collect();
        let rest: Vec<usize> = (0..deps.len()).filter(|n| out[*n].is_none()).collect();
        let answers = web::get(&rest.iter().map(|n| format!("{AUR}/rpc/v5/search/{}?by=provides", escape(wish(&deps[*n]).0))).collect::<Vec<_>>(), self.room, self.stop);
        for (n, a) in rest.into_iter().zip(answers) {
            let names = providers(&a.map_err(|m| self.missed(m, AUR))?);
            let mut found = self.look(&names.iter().map(|p| (p.clone(), deps[n].clone())).collect::<Vec<_>>())?;
            out[n] = names.iter().find_map(|p| found.remove(p));
        }
        Ok(out)
    }

    /// Fetches the recipes of all these, several at once.
    pub fn fetch(&self, v: &[Found]) -> Result<Vec<Recipe>, Fail> { each(v, &|f| self.one(f)) }
    fn one(&self, f: &Found) -> Result<Recipe, Fail> {
        let room = Room::new(&self.o.cache)?;
        let d = room.path();
        // Nothing of git's own settings counts, no hook runs, and nothing is unpacked.
        if !git(d, &["init", "-q", "--bare", "--template=", "r.git"]).status()?.success() { return Err(Fail::Other("git init".into())); }
        let url = format!("{}/{}.git", if f.commit.is_some() { VAUR } else { AUR }, f.base);
        let mut c = git(&d.join("r.git"), &["-c", "protocol.allow=never", "-c", "protocol.https.allow=always", "-c", "http.followRedirects=false", "-c", "http.lowSpeedLimit=256", "-c", "http.lowSpeedTime=30", "-c", "http.userAgent=simaur", "-c", "credential.helper=", "fetch", "-q", "--no-tags", "--no-recurse-submodules", "--no-write-fetch-head", "--no-auto-maintenance"]);
        // VAUR can't do that, and the state that was looked at may not be the last one.
        if f.commit.is_none() { c.arg("--depth=1"); }
        let mut out = vec![];
        if !run(c.args(["--", &url, "HEAD:refs/heads/simaur"]), self.stop, Some(LONG), true, &mut |b| if out.len() < LARGE { out.extend_from_slice(b) })? {
            let out = String::from_utf8_lossy(&out);
            return Err(if out.contains("No space left on device") || out.contains("Disk quota exceeded") { Fail::Space } else if out.contains("find remote ref") || out.contains("/' not found") { Fail::Missing(vec![f.name.clone()]) } else { self.missed(if out.contains("Could not resolve") || out.contains("Failed to connect") || out.contains("Couldn't connect") { Miss::Down } else { Miss::Server }, &url) });
        }
        let at = f.commit.as_deref().unwrap_or("refs/heads/simaur");
        let bad = || Fail::Recipe(f.base.clone());
        let commit = said(&mut git(&d.join("r.git"), &["rev-parse", "--verify", "-q", "--end-of-options", at]), self.stop, HERE, 100).map(|b| String::from_utf8_lossy(&b).trim().to_owned()).filter(|c| is_commit(c)).ok_or_else(bad)?;
        let files = files(&d.join("r.git"), &commit, self.stop).ok_or_else(bad)?;
        Recipe::new(files, url, commit, f.verdict.clone()).filter(|r| r.base == f.base && r.info.packages().any(|n| n == f.name)).ok_or_else(bad)
    }
}
fn judged(j: &Json) -> (u8, String) {
    let why: Vec<String> = j.list("Findings").iter().filter_map(|f| if let Json::Text(t) = f { Some(pacman::clean(t)) } else { None }).collect();
    (j.number("Score").map_or(10, |n| n.clamp(1.0, 10.0) as u8), why.join(" ").chars().take(2000).collect())
}
/// The names of those that provide something, the one with the most votes first.
fn providers(b: &[u8]) -> Vec<String> {
    let Some(j) = Json::read(&String::from_utf8_lossy(b)) else { return vec![] };
    let mut v: Vec<(f64, &str)> = j.list("results").iter().filter_map(|r| Some((r.number("NumVotes").unwrap_or(0.0), r.text("Name").filter(|n| is_name(n))?))).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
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
        assert_eq!(judged(&j(r#"{"Score":80,"Findings":["a\u001b[2J","b"]}"#)), (10, "a[2J b".into()));
        assert_eq!(judged(&j("{}")), (10, String::new()));
        assert_eq!(providers(br#"{"results":[{"Name":"a","NumVotes":2},{"Name":"b","NumVotes":30},{"Name":"-bad","NumVotes":99}]}"#), ["b", "a"]);
        assert!(providers(b"<html>").is_empty() && is_commit(&"a1".repeat(20)) && !is_commit("HEAD") && !is_commit(&"A1".repeat(20)));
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
