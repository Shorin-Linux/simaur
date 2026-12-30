//! Builds a recipe somebody has decided about.
//!
//! Shut in, it's built without a network first, and once more with one if it turns out that it can't do without. Its sources are fetched before that, by makepkg itself, in the same place.

use std::fs::{self, File};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::check::{is_name, is_version};
use crate::jail::{Run, WITH, jail, writes};
use crate::pacman::{Local, clean};
use crate::plan::{For, Plan, sum_of};
use crate::process::{Plain, Room, watched};
use crate::recipe::Recipe;
use crate::versions::wish;
use crate::{Fail, Options, web};

/// Why something couldn't be built.
#[derive(Clone, PartialEq, Debug)]
pub enum Why { /** What it was built from isn't there any more, or can't be had. */ Sources, /** It isn't what the recipe says, by its sum. */ Sums, /** It can't be told who signed it. */ Signature, /** It was built, but this package isn't among what came out. */ Lacks(String), /** What came out can't be read. */ Package, /** This one, which it's built with, couldn't be built itself. */ Needs(String), /** The rest: it says so itself. */ Failed }
/// Something about a package that only shows once it's built: that it takes something's place or passes for it, or a script that root runs and that none of the recipe's files is.
#[derive(Clone, PartialEq, Debug)]
pub enum Odd { Replaces(String), Provides(String), Script(Vec<u8>) }
/// A package that was built: the open file itself, so that nobody can put another one in its place.
#[derive(Debug)]
pub struct Built { /** The recipe it's from. */ pub base: String, pub file: File, pub size: u64, pub sum: String, pub local: Local, /** What the recipe hadn't said. */ pub odd: Vec<Odd> }
/// Another handle for the same file, with a place in it of its own.
pub fn again(f: &File) -> std::io::Result<File> { File::open(format!("/proc/self/fd/{}", f.as_raw_fd())) }

/// Who has the keys that sources are signed with. The second one leaves out whose they are, which gpg may not take.
const KEYS: [&str; 2] = ["https://keyserver.ubuntu.com/pks/lookup?op=get&options=mr&search=0x", "https://keys.openpgp.org/vks/v1/by-fingerprint/"];
/// How many keys one recipe may name.
const RING: usize = 32;
/// What's built with these gets half of itself from the network then.
const FETCHERS: [&str; 13] = ["npm", "pnpm", "yarn", "nodejs", "corepack", "cargo", "rust", "rustup", "go", "dotnet-sdk", "fvm", "maven", "gradle"];
/// What tries for minutes before it says that there's no network. meson does, for each project it wants.
const SILENT: [&str; 1] = ["subprojects download"];
/// What programs say when they'd have needed one. The first is makepkg's own, about recipes that ask for their checksums there.
const ALONE: [&str; 13] = ["does not allow empty values", "Could not resolve host", "Could not resolve proxy", "Temporary failure in name resolution", "Name or service not known", "getaddrinfo", "EAI_AGAIN", "etwork is unreachable", "dial tcp", "failed to lookup address", "nodename nor servname", "UnknownHostException", "NameResolutionError"];
const FULL: [&str; 3] = ["No space left on device", "Disk quota exceeded", "Failure writing output to destination"];
/// As much is kept of the end of what it says, and of a line.
const END: usize = 64 << 10;
/// What a package may say about itself, in bytes.
const ABOUT: usize = 8 << 20;

fn wants_network(r: &Recipe) -> bool { r.info.tools().iter().any(|t| FETCHERS.contains(&wish(t).0)) || { let s = r.pkgbuild(); SILENT.iter().any(|c| s.contains(c)) } }
fn is_signed(s: &str) -> bool {
    // makepkg goes by what it's called here, not there.
    let (name, url) = s.split_once("::").unwrap_or((s, s));
    let end = name.split(['?', '#']).next().unwrap_or(name);
    [".sig", ".asc", ".sign"].iter().any(|e| end.ends_with(e)) || url.contains("signed") && url.contains(['?', '#'])
}
/// Why makepkg didn't go on, by what it says. `lost` if something couldn't be reached.
fn failed(out: &str, lost: bool, base: &str) -> Fail {
    let has = |s: &str| out.contains(s);
    let why = if FULL.iter().any(|s| has(s)) { return Fail::Space } else if has("PGP signatures could not be verified") { Why::Signature } else if has("did not pass the validity check") { Why::Sums }
        else if has("Failure while downloading") || has("Failure while updating") || has("Failure while cloning") { if lost || ALONE.iter().any(|s| has(s)) { return Fail::Offline; } Why::Sources } else { Why::Failed };
    Fail::Build { base: base.into(), why }
}
/// The end of what's said, and what can't be done without a network as soon as that's said.
#[derive(Default)]
struct Ear { all: Vec<u8>, from: usize }
impl Ear {
    fn hear(&mut self, b: &[u8]) -> bool {
        self.all.extend_from_slice(b);
        // From where the last line began, as only a part of it may have been there.
        let s = String::from_utf8_lossy(&self.all[self.from..]);
        let asks = ALONE.iter().any(|a| s.contains(a));
        self.from = self.all.iter().rposition(|b| *b == b'\n').map_or(self.from, |i| i + 1).max(self.all.len().saturating_sub(4096));
        if self.all.len() > END * 2 { let cut = (self.all.len() - END).min(self.from); self.all.drain(..cut); self.from -= cut; }
        asks
    }
    fn text(&self) -> String { String::from_utf8_lossy(&self.all).into_owned() }
}

/// The keys its sources are signed with. One that can't be had shows when they're checked.
fn keys(d: &Path, r: &Recipe, shut: bool, room: &Room, stop: &AtomicBool) -> Result<(), Fail> {
    if !r.info.sources().iter().any(|s| is_signed(s)) { return Ok(()); }
    let names: Vec<String> = r.info.whole("validpgpkeys").iter().filter(|k| matches!(k.len(), 40 | 64) && k.bytes().all(|b| b.is_ascii_hexdigit())).take(RING).map(|k| k.to_ascii_uppercase()).collect();
    if names.is_empty() { return Ok(()); }
    // In a folder that isn't there yet gpg keeps them with a server of its own, which it can't start there. Each run gets a copy.
    fs::DirBuilder::new().mode(0o700).create(d.join("keys"))?;
    let mut got: Vec<Option<Vec<u8>>> = names.iter().map(|k| r.files.iter().find(|f| f.path.eq_ignore_ascii_case(&format!("keys/pgp/{k}.asc"))).map(|f| f.bytes.clone())).collect();
    for at in KEYS {
        let rest: Vec<usize> = (0..names.len()).filter(|n| got[*n].is_none()).collect();
        for (n, b) in rest.iter().zip(web::get(&rest.iter().map(|n| format!("{at}{}", names[*n])).collect::<Vec<_>>(), room, stop)) { got[*n] = b.ok(); }
    }
    for b in got.into_iter().flatten() {
        fs::write(d.join("key"), b)?;
        let mut c = if shut { let mut c = jail(d); writes(&mut c, d, "keys"); c.args(["--", "gpg", "--homedir", "/build/keys"]); c } else { let mut c = watched("/usr/bin/gpg"); c.arg("--homedir").arg(d.join("keys")); c };
        c.args(["--batch", "--quiet", "--no-autostart", "--import"]).stdin(File::open(d.join("key"))?).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status()?;
    }
    Ok(())
}
/// Puts the files of what was built before where the next one is built with them: what it needs, and what that needs itself.
fn lay(d: &Path, mut needs: Vec<String>, built: &[Built]) -> Result<bool, Fail> {
    let to = d.join(WITH);
    let is = |p: &Path| p.symlink_metadata().is_ok_and(|m| m.is_dir());
    let mut any = false;
    // The last ones first, as what they need came before them.
    for b in built.iter().rev() {
        if !needs.iter().any(|d| b.local.serves(d)) { continue; }
        needs.extend(b.local.depends.iter().cloned());
        any = true;
        fs::create_dir_all(to.join("usr"))?;
        let mut c = jail(d);
        writes(&mut c, d, WITH);
        c.args(["--", "bsdtar", "-xf", "/proc/self/fd/0", "-C", "/build/with", "--no-same-permissions", /* What pacman knows about it. */ "--exclude", "^.[A-Z]*"]).stdin(again(&b.file)?);
        // What the next one gets in the place of the system's are folders. A link there would be followed from outside.
        let fine = c.output()?.status.success() && is(&to.join("usr")) && fs::read_dir(to.join("usr"))?.all(|e| e.is_ok_and(|e| is(&e.path()))) && (is(&to.join("opt")) || to.join("opt").symlink_metadata().is_err());
        if !fine { return Err(Fail::Build { base: b.base.clone(), why: Why::Package }); }
    }
    Ok(any)
}

/// What a package says about itself, and the script root would run. None if it isn't one, or if it's one that could be taken for something else.
fn about(d: &Path, f: &File, shut: bool, stop: &AtomicBool) -> Option<(String, Option<Vec<u8>>)> {
    let mut c = if shut { let mut c = jail(d); c.args(["--", "bsdtar"]); c } else { watched("/usr/bin/bsdtar") };
    c.args(["-cf", "-", "--format=ustar"]);
    for n in [".PKGINFO", ".INSTALL"] { for p in ["", "./"] { c.arg("--include").arg(format!("{p}{n}")); } }
    let b = crate::process::said(c.arg("@/proc/self/fd/0").stdin(again(f).ok()?), stop, std::time::Duration::from_secs(600), ABOUT)?;
    let (mut info, mut script, mut rest) = (None, None, &b[..]);
    while let Some((head, more)) = rest.split_at_checked(512).filter(|(h, _)| h[0] != 0) {
        let word = |a: usize, n: usize| std::str::from_utf8(&head[a..a + n]).ok().map(|s| s.trim_end_matches(['\0', ' ']));
        let size = usize::from_str_radix(word(124, 12)?.trim(), 8).ok()?;
        let text = more.get(..size)?.to_vec();
        let to = match word(0, 100)? { ".PKGINFO" => &mut info, ".INSTALL" => &mut script, _ => return None };
        if !matches!(head[156], b'0' | 0) || to.replace(text).is_some() { return None; }
        rest = more.get(size.next_multiple_of(512)..)?;
    }
    Some((String::from_utf8(info?).ok()?, script))
}
fn local(info: &str) -> Option<Local> {
    let of = |k: &str| info.lines().filter_map(|l| l.split_once(" = ")).filter(|(n, _)| *n == k).map(|(_, v)| v.trim().to_owned()).collect::<Vec<_>>();
    let ([name], [version]) = (&of("pkgname")[..], &of("pkgver")[..]) else { return None };
    // pacman takes more for a blank than this does.
    if info.contains(|c: char| c.is_control() && c != '\n') || !is_name(name) || !is_version(version) { return None; }
    Some(Local { name: name.clone(), version: version.clone(), conflicts: of("conflict"), provides: of("provides"), depends: of("depend") })
}
/// What of it isn't as the recipe says, of all that pacman goes by. The recipe's list is made without its functions being run, so an honest one may add something there. What it can't be together with is compared when it's installed.
fn odd(r: &Recipe, l: &Local, info: &str, script: Option<Vec<u8>>) -> Vec<Odd> {
    let mut v: Vec<Odd> = script.filter(|s| !r.files.iter().any(|f| f.bytes == *s)).map(Odd::Script).into_iter().collect();
    // A library of python's has the version of the one there is in its name.
    let plain = |s: &str| { let n = wish(s).0; n.split_once(".so").map_or_else(|| n.to_owned(), |(a, b)| format!("{}.so{b}", a.replace(|c: char| c.is_ascii_digit(), ""))) };
    for (k, w) in info.lines().filter_map(|l| l.split_once(" = ")) {
        let (key, new) = match k { "replaces" => (k, Odd::Replaces(clean(w))), "provides" => (k, Odd::Provides(clean(w))), _ => continue };
        if !r.info.of(&l.name, key).iter().any(|s| plain(s) == plain(w)) && !v.contains(&new) { v.push(new); }
    }
    v
}

impl Plan {
    /// Builds the packages of one part, which are added to `built`. All parts before it have to be built already, and if it isn't shut in, they have to be installed. `out` gets all that's said meanwhile, without what a terminal would do more with than show it.
    pub fn build(&self, n: usize, built: &mut Vec<Built>, o: &Options, stop: &AtomicBool, out: &mut dyn FnMut(&[u8])) -> Result<(), Fail> {
        let part = &self.aur[n];
        if self.sandbox && !o.sandbox { return Err(Fail::Sandbox); }
        let needs = part.recipe.info.needs(&part.names());
        if let Some(p) = self.aur[..n].iter().find(|p| p.packages.iter().any(|q| needs.iter().any(|d| p.recipe.info.serves(&q.0, d)) && !built.iter().any(|b| b.local.name == q.0))) { return Err(Fail::Build { base: part.recipe.base.clone(), why: Why::Needs(p.recipe.base.clone()) }); }
        let made = make(&part.recipe, &part.names(), built, self.sandbox, o, stop, out);
        if stop.load(Relaxed) { return Err(Fail::Stopped); }
        built.extend(made?);
        Ok(())
    }
    /// What a package is there for.
    pub fn why(&self, b: &Built) -> For { self.aur.iter().filter(|p| p.recipe.base == b.base).flat_map(|p| &p.packages).find(|n| n.0 == b.local.name).map_or(For::Build, |n| n.1) }
}
fn make(r: &Recipe, names: &[&str], built: &[Built], shut: bool, o: &Options, stop: &AtomicBool, out: &mut dyn FnMut(&[u8])) -> Result<Vec<Built>, Fail> {
    let room = Room::new(&o.cache)?;
    let d = room.path();
    for n in ["recipe", "from"] { fs::create_dir(d.join(n))?; }
    r.write(&d.join("recipe"))?;
    File::create(d.join("pacman.conf"))?.write_all(b"[options]\nArchitecture = auto\n")?;
    keys(d, r, shut, &room, stop)?;
    let mut shown = Plain::default();
    let (mut own, mut with) = (vec!["--nocheck"], false);
    if shut {
        if r.info.sources().iter().any(|s| s.contains("://")) {
            let mut ear = Ear::default();
            let (ok, lost) = Run::new(d, true)?.makepkg(false, true, &["--verifysource", "--skippgpcheck"], stop, &mut |b| { ear.hear(b); out(&shown.pass(b)) })?;
            if stop.load(Relaxed) { return Err(Fail::Stopped); }
            if !ok { return Err(failed(&ear.text(), lost, &r.base)); }
            // It has what it needs of a project, and what's built is what was fetched.
            own.push("--holdver");
        }
        with = lay(d, r.info.needs(names), built)?;
    }
    let mut net = !shut || wants_network(r);
    let run = loop {
        let run = Run::new(d, shut)?;
        let (mut ear, this) = (Ear::default(), AtomicBool::new(false));
        let mut asks = false;
        let over = AtomicBool::new(false);
        let (ok, lost) = std::thread::scope(|s| {
            // It's to stop for one reason or the other.
            let watch = s.spawn({ let (over, this) = (&over, &this); move || while !over.load(Relaxed) { if stop.load(Relaxed) { this.store(true, Relaxed); } std::thread::park_timeout(std::time::Duration::from_millis(100)); } });
            // Some try again and again before they give up, so that's seen as soon as it's said.
            let r = run.makepkg(with, net && shut, &own, &this, &mut |b| { if ear.hear(b) && !net { asks = true; this.store(true, Relaxed); } out(&shown.pass(b)) });
            over.store(true, Relaxed);
            watch.thread().unpark();
            r
        })?;
        if stop.load(Relaxed) { return Err(Fail::Stopped); }
        if ok { break run; }
        if !asks { return Err(failed(&ear.text(), lost, &r.base)); }
        net = true;
    };
    let bad = |why| Fail::Build { base: r.base.clone(), why };
    let mut v: Vec<Built> = vec![];
    for file in run.made(names)? {
        let Some((info, script)) = about(d, &file, shut, stop) else { continue };
        let Some(local) = local(&info).filter(|l| names.contains(&l.name.as_str()) && !v.iter().any(|b| b.local.name == l.name)) else { continue };
        v.push(Built { base: r.base.clone(), size: file.metadata()?.len(), sum: sum_of(again(&file)?)?, odd: odd(r, &local, &info, script), local, file });
    }
    if let Some(n) = names.iter().find(|n| !v.iter().any(|b| b.local.name == **n)) { return Err(bad(Why::Lacks((*n).into()))); }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::tests::recipe;
    #[test]
    fn what_it_says() {
        assert_eq!(["a.tar.gz.sig", "https://a/b.asc?raw=1", "Release.sig::http://a/Release.gpg", "p::git+https://x/p#tag=1?signed", "a.tar", "signed.tar", "x::https://a/b.asc"].map(is_signed), [true, true, true, true, false, false, false]);
        let why = |w| Fail::Build { base: "a".into(), why: w };
        for (s, lost, f) in [("curl: (6) Could not resolve host: x\n==> ERROR: Failure while downloading https://x", false, Fail::Offline), ("==> ERROR: Failure while downloading x", true, Fail::Offline), ("==> ERROR: Failure while downloading x", false, why(Why::Sources)), ("==> ERROR: A failure occurred in build().", true, why(Why::Failed)), ("cc: No space left on device", false, Fail::Space), ("==> ERROR: One or more files did not pass the validity check!", false, why(Why::Sums)), ("==> ERROR: One or more PGP signatures could not be verified!", false, why(Why::Signature))] { assert_eq!(failed(s, lost, "a"), f, "{s}"); }
        let mut e = Ear::default();
        assert!(!e.hear(b"a\nCould not res") && e.hear(b"olve host") && e.hear(b"\nb") && !e.hear(b"\nc\n"));
        for _ in 0..100 { e.hear(&[b'x'; 9000]); }
        assert!(e.all.len() <= END * 2 + 9000 && !e.hear(b"\n") && e.hear(b"getaddrinfo"));
    }
    #[test]
    fn what_has_a_network_at_once() {
        let of = |tool: &str, build: &str| { let mut r = recipe("a", &format!("\tmakedepends = {tool}")); r.files.iter_mut().find(|f| f.path == "PKGBUILD").unwrap().bytes = build.into(); wants_network(&r) };
        assert_eq!([of("cargo", ""), of("meson", "meson subprojects download"), of("meson", "arch-meson . build"), of("git", "")], [true, true, false, false]);
    }
    #[test]
    fn what_a_recipe_has_not_said() {
        let r = recipe("a", "\tprovides = libboost_mpi_python.so\n\tprovides = b=1");
        let of = |info: &str, script: Option<&str>| { let i = format!("pkgname = a\npkgver = 1-1\n{info}"); odd(&r, &local(&i).unwrap(), &i, script.map(Into::into)) };
        assert_eq!(of("provides = libboost_mpi_python314.so=1.90.0-64\nprovides = b=2\nconflict = whatever\nreplaces = c<2\nprovides = libboost_mpi.so\nprovides = b1\n", None), [Odd::Replaces("c<2".into()), Odd::Provides("libboost_mpi.so".into()), Odd::Provides("b1".into())]);
        // One of the files that were looked at, or another one.
        assert_eq!((of("", Some("package() { :; }\n")), of("", Some("id"))), (vec![], vec![Odd::Script(b"id".to_vec())]));
        for no in ["", "pkgname = a\n", "pkgname = a\npkgname = b\npkgver = 1-1\n", "pkgname = -a\npkgver = 1-1\n", "pkgname = a\npkgver = 1 1\n", "pkgname = a\npkgver = 1-1\n\u{b}replaces = x\n", "pkgname = a\npkgver = 1-1\r\n"] { assert_eq!(local(no), None, "{no:?}"); }
    }
    #[test]
    fn what_is_in_a_package() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let of = |files: &[(&str, &str)]| {
            let p = d.join("p.tar.zst");
            let w = d.join("w");
            fs::remove_dir_all(&w).ok();
            let mut lists = vec![];
            // One after the other, as two may have the same name.
            for (n, (name, text)) in files.iter().enumerate() { let w = w.join(n.to_string()); fs::create_dir_all(&w).unwrap(); fs::write(w.join("x"), text).unwrap(); lists.push(format!("@{}", d.join(format!("{n}.tar")).display())); assert!(std::process::Command::new("bsdtar").args(["-cf"]).arg(d.join(format!("{n}.tar"))).arg("-C").arg(&w).args(["-s", &format!(",x,{name},"), "x"]).status().unwrap().success()); }
            assert!(std::process::Command::new("bsdtar").args(["--zstd", "-cf"]).arg(&p).args(&lists).status().unwrap().success());
            about(d, &File::open(&p).unwrap(), false, &AtomicBool::new(false))
        };
        assert_eq!(of(&[(".PKGINFO", "a = b\n"), ("usr", "x"), (".INSTALL", "i")]), Some(("a = b\n".into(), Some(b"i".to_vec()))));
        assert_eq!(of(&[(".PKGINFO", "a")]), Some(("a".into(), None)));
        for no in [&[("usr", "x")][..], &[(".PKGINFO", "a"), (".PKGINFO", "b")], &[(".PKGINFO", "a"), ("./.INSTALL", "b")]] { assert_eq!(of(no), None, "{no:?}"); }
    }
}
