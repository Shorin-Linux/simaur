//! What a recipe says about itself in its .SRCINFO, which is read without running any of it.

use std::collections::HashMap;

use crate::check::{is_name, is_version};
use crate::pacman::Local;
use crate::versions::{fits, wish};

/// The processor recipes are for, besides "any".
pub const MACHINE: &str = std::env::consts::ARCH;
const GIT: &str = "git+";
/// What's built with these gets half of itself from the network then.
const FETCHERS: [&str; 13] = ["npm", "pnpm", "yarn", "nodejs", "corepack", "cargo", "rust", "rustup", "go", "dotnet-sdk", "fvm", "maven", "gradle"];

type Keys = HashMap<String, Vec<String>>;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info { pub base: String, pub version: String, all: Keys, each: Vec<(String, Keys)> }
impl Info {
    pub fn read(s: &str) -> Option<Self> {
        let mut i = Info::default();
        // Some are written on Windows.
        for l in s.lines() {
            let Some((k, v)) = l.split_once('=').map(|(k, v)| (k.trim_ascii(), v.trim_ascii())).filter(|(k, _)| !k.starts_with('#')) else { continue };
            match k {
                "pkgbase" => i.base = v.into(),
                "pkgname" => i.each.push((v.into(), HashMap::new())),
                _ => { let m = i.each.last_mut().map_or(&mut i.all, |e| &mut e.1); let e = m.entry(k.to_owned()).or_default(); if !v.is_empty() { e.push(v.into()); } }
            }
        }
        let one = |k: &str| i.all.get(k).and_then(|v| v.first()).map_or("", String::as_str);
        let v = format!("{}-{}", one("pkgver"), one("pkgrel"));
        i.version = match one("epoch") { "" | "0" => v, e => format!("{e}:{v}") };
        (is_name(&i.base) && is_version(&i.version) && !i.each.is_empty() && i.packages().all(is_name)).then_some(i)
    }
    /// The packages it makes.
    pub fn packages(&self) -> impl Iterator<Item = &str> { self.each.iter().map(|e| e.0.as_str()) }
    /// What one of its packages says, or else what's said for all of them.
    pub fn of(&self, name: &str, key: &str) -> Vec<String> {
        let e = self.each.iter().find(|e| e.0 == name);
        [key.to_owned(), format!("{key}_{MACHINE}")].iter().flat_map(|k| e.and_then(|e| e.1.get(k)).or_else(|| self.all.get(k)).cloned().unwrap_or_default()).collect()
    }
    /// What's said once for all of them.
    pub fn whole(&self, key: &str) -> Vec<String> { self.of("", key) }
    pub fn fits_here(&self, name: &str) -> bool { self.of(name, "arch").iter().any(|a| a == "any" || a == MACHINE) }
    /// One of its packages as it would be once it's installed.
    pub fn as_local(&self, name: &str) -> Local { Local { name: name.into(), version: self.version.clone(), conflicts: self.of(name, "conflicts"), provides: self.of(name, "provides"), depends: self.of(name, "depends") } }
    /// Whether one of its packages is what's needed there.
    pub fn serves(&self, name: &str, dep: &str) -> bool { fits(name, &self.version, &self.of(name, "provides"), dep) }
    /// What has to be there to build these.
    pub fn tools(&self) -> Vec<String> {
        let mut v = self.whole("makedepends");
        if self.sources().iter().any(|s| s.contains(GIT)) && !v.iter().any(|t| t == "git") { v.push("git".into()); }
        v
    }
    /// The first of these that gets what it wants from the network by itself while building.
    pub fn fetcher(&self) -> Option<String> { self.tools().into_iter().find(|t| FETCHERS.contains(&wish(t).0)) }
    /// What has to be there to build and run these.
    pub fn needs(&self, names: &[&str]) -> Vec<String> { names.iter().flat_map(|n| self.of(n, "depends")).chain(self.tools()).collect() }
    pub fn sources(&self) -> Vec<String> { self.whole("source") }
    /// The sources that are the last state of something, whoever may be asked for it.
    pub(crate) fn projects(&self) -> Vec<String> { self.sources().into_iter().filter(|s| moves(s)).collect() }
    /// What's known of a recipe if it's only that.
    pub(crate) fn of_projects(base: &str, version: &str, v: Vec<String>) -> Info { Info { base: base.into(), version: version.into(), all: HashMap::from([("source".to_owned(), v)]), each: vec![(base.into(), HashMap::new())] } }
    /// All projects whose last state counts, and which of their branches. The one that's called like the package comes first, as its commit is the most likely one to be in the version.
    pub fn moving(&self) -> Vec<(String, String)> { self.states().into_iter().map(|s| s.1).collect() }
    /// The same, each with the folder makepkg has it in.
    pub(crate) fn states(&self) -> Vec<(String, (String, String))> {
        let mut v: Vec<(String, (String, String))> = vec![];
        for s in self.sources() { if let Some(x) = last_state(&s) && !v.iter().any(|v| v.1 == x) { v.push((folder(&s).into(), x)); } }
        v.sort_by_key(|(_, (url, _))| url.trim_end_matches('/').rsplit('/').next().map(|n| n.trim_end_matches(".git")) != Some(self.base.trim_end_matches("-git")));
        v
    }
    /// Whether it's made from the last state of a project that isn't one of those.
    pub(crate) fn is_beyond(&self) -> bool { self.sources().iter().any(|s| moves(s) && last_state(s).is_none()) }
}
/// Whether a source is the last state of something, whoever may be asked for it.
fn moves(source: &str) -> bool {
    let url = source.split_once("::").map_or(source, |s| s.1);
    let (url, what) = url.split_once('#').unwrap_or((url, ""));
    let way = url.split(':').next().unwrap_or("");
    url.contains(':') && (way.contains('+') || ["git", "svn", "hg", "bzr", "fossil"].contains(&way)) && (what.is_empty() || what.starts_with("branch="))
}
/// How makepkg calls a project's repository.
fn folder(source: &str) -> &str {
    if let Some((name, _)) = source.split_once("::") { return name; }
    let s = source.split(['#', '?']).next().unwrap_or("");
    let s = s.strip_suffix('/').unwrap_or(s);
    s.rsplit('/').next().and_then(|n| n.split(".git").next()).unwrap_or("")
}
fn last_state(source: &str) -> Option<(String, String)> {
    let url = source.split_once("::").map_or(source, |s| s.1);
    let (url, what) = url.split_once('#').unwrap_or((url, ""));
    let url = url.strip_prefix(GIT).or_else(|| url.starts_with("git://").then_some(url))?.split('?').next()?;
    // It's the same place nearly everywhere, and without anybody in between.
    let url = url.strip_prefix("git://").map_or_else(|| url.to_owned(), |r| format!("https://{r}"));
    let plain = |s: &str| !s.is_empty() && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_graphic());
    if !url.starts_with("https://") || !plain(&url) { return None; }
    match what.split_once('=') { None if what.is_empty() => Some((url, "HEAD".into())), Some(("branch", b)) if plain(b) => Some((url, format!("refs/heads/{b}"))), _ => None }
}
/// Whether a recipe only finds out while it's built which version it makes.
pub fn finds_version(pkgbuild: &str) -> bool { pkgbuild.match_indices("pkgver").any(|(i, w)| pkgbuild[i + w.len()..].trim_start_matches([' ', '\t']).starts_with('(') || pkgbuild[..i].trim_end_matches([' ', '\t']).ends_with("function")) }

#[cfg(test)]
pub mod tests {
    use super::*;
    const WPS: &str = "pkgbase = wps-office-cn\n\tpkgver = 12.1.2\n\tpkgrel = 3\n\tepoch = 1\n\tarch = x86_64\n\tmakedepends = libarchive\n\tdepends = gtk3\n\tsource_x86_64 = wps.deb::https://wps-linux-personal.wpscdn.cn/wps/x.deb?t=1\n\tsha256sums_x86_64 = 00\n\npkgname = wps-office-cn\n\tinstall = wps-office-cn.install\n\tdepends = fontconfig\n\tdepends = libxrender\n\tconflicts = wps-office\n\npkgname = wps-office-mime-cn\n\tdepends = \n";
    pub fn info(name: &str, more: &str) -> Info { Info::read(&format!("pkgbase = {name}\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n{more}\n\npkgname = {name}\n")).unwrap() }

    #[test]
    fn reads_srcinfo() {
        let i = Info::read(WPS).unwrap();
        assert_eq!((i.base.as_str(), i.version.as_str(), i.packages().count()), ("wps-office-cn", "1:12.1.2-3", 2));
        assert_eq!(i.needs(&["wps-office-cn"]), ["fontconfig", "libxrender", "libarchive"]);
        assert_eq!(i.needs(&["wps-office-mime-cn"]), ["libarchive"]);
        assert_eq!((i.as_local("wps-office-cn").conflicts, i.sources().len(), i.fits_here("wps-office-cn")), (vec!["wps-office".to_owned()], 1, MACHINE == "x86_64"));
        assert_eq!(Info::read(&WPS.replace('\n', "\r\n")), Some(i));
        for bad in ["", "pkgbase = a", "pkgbase = -a\npkgver = 1\npkgrel = 1\npkgname = a", "pkgbase = a\npkgver = 1\npkgrel = 1\npkgname = ../a", "pkgbase = a\npkgver = 1 2\npkgrel = 1\npkgname = a"] { assert_eq!(Info::read(bad), None, "{bad}"); }
    }
    #[test]
    fn made_from_a_last_state() {
        let of = |v: &str, base: &str| info(base, &v.split(' ').map(|s| format!("\tsource = {s}\n")).collect::<String>()).moving().into_iter().map(|(u, a)| format!("{} {a}", u.rsplit('/').next().unwrap())).collect::<Vec<_>>();
        assert_eq!(of("git+https://github.com/docker/cli.git git+https://github.com/moby/moby.git git+https://github.com/krallin/tini.git#tag=v1 docker.sysusers", "docker-git"), ["cli.git HEAD", "moby.git HEAD"]);
        assert_eq!(of("cling-llvm::git+https://a.org/llvm-project.git#branch=cling-llvm13 cling::git+https://a.org/cling.git#branch=master cling::git+https://a.org/cling.git#branch=master", "cling-git"), ["cling.git refs/heads/master", "llvm-project.git refs/heads/cling-llvm13"]);
        assert_eq!(of("git://a.org/x?signed", "x"), ["x HEAD"]);
        for no in ["git+ssh://a.org/x", "git+file:///etc", "https://a.org/x.git", "git+https://a.org/x#commit=1", "git+https://a.org/x#branch=-x", "hg+https://a.org/x", "git+-x"] { assert!(of(no, "x").is_empty(), "{no}"); }
        assert_eq!((info("a", "\tsource = git+https://a.org/x").tools(), info("a", "\tsource = x\n\tmakedepends = cmake").tools()), (vec!["git".to_owned()], vec!["cmake".to_owned()]));
        let of = |s: &str| info("a-git", &format!("\tsource = {s}")).is_beyond();
        assert!(["git+http://a.org/a", "x::git+ssh://a.org/a.git#branch=b", "svn+https://a.org/a", "hg+https://a.org/a", "svn://a.org/a", "bzr+lp:a"].iter().all(|s| of(s)));
        assert!(!["git+https://a.org/a", "git+http://a.org/a#tag=v1", "hg+https://a.org/a#revision=1", "https://a.org/a.tar.gz", "a.patch", "git"].iter().any(|s| of(s)));
        // As makepkg calls them.
        for (s, n) in [("git+https://a.org/x/b.git", "b"), ("git+https://a.org/b/?signed#branch=c/d", "b"), ("b.git::git+https://a.org/x", "b.git"), ("git+https://a.org/b.git.old", "b"), ("git+https://a.org/..", "..")] { assert_eq!(folder(s), n); }
        for (s, r) in [("pkgver() {\n", true), ("  pkgver ()\n{", true), ("function pkgver {", true), ("pkgver=1\necho \"$pkgver\"\n", false)] { assert_eq!(finds_version(s), r, "{s}"); }
    }
}
