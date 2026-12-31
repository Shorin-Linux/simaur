//! Builds a recipe somebody has decided about.
//!
//! Shut in, it's built without a network first, and once more with one if it turns out that it can't do without. Its sources are fetched before that, by makepkg itself, in the same place.

use std::fs::{self, File};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::check::{is_name, is_version};
use crate::fresh::{self, GIT, PROJECTS};
use crate::jail::{Run, WITH, commit, jail, weight, writes};
use crate::notes::{Note, now};
use crate::pacman::{Local, clean, installed};
use crate::plan::{For, Plan, sum_of};
use crate::process::{Plain, Room, remove, watched};
use crate::recipe::{Recipe, is_behind};
use crate::versions::wish;
use crate::{Fail, Options, web};

/// Why something couldn't be built.
#[derive(Clone, PartialEq, Debug)]
pub enum Why { /** What it was built from isn't there any more, or can't be had. */ Sources, /** It isn't what the recipe says, by its sum. */ Sums, /** It can't be told who signed it. */ Signature, /** It was built, but this package isn't among what came out. */ Lacks(String), /** What came out is older than what's installed. A project may have been put back, or its version is made up anew. */ Older { name: String, made: String, has: String }, /** What came out can't be read. */ Package, /** This one, which it's built with, couldn't be built itself. */ Needs(String), /** The rest: it says so itself. */ Failed }
impl Why {
    /// A name for other programs, and the package it's about if that isn't what was built.
    pub fn kind(&self) -> (&'static str, Option<&str>) { match self { Why::Sources => ("sources", None), Why::Sums => ("sums", None), Why::Signature => ("signature", None), Why::Lacks(n) => ("lacks", Some(n)), Why::Older { name, .. } => ("older", Some(name)), Why::Package => ("package", None), Why::Needs(n) => ("needs", Some(n)), Why::Failed => ("failed", None) } }
}
/// Something about a package that only shows once it's built: that it takes something's place or passes for it, or a script that root runs and that none of the recipe's files is.
#[derive(Clone, PartialEq, Debug)]
pub enum Odd { Replaces(String), Provides(String), Script(Vec<u8>), /** It has another version than this one, which its recipe has. */ Version(String) }
/// A package that was built: the open file itself, so that nobody can put another one in its place.
#[derive(Debug)]
pub struct Built { /** The recipe it's from. */ pub base: String, pub file: File, pub size: u64, pub sum: String, pub local: Local, /** Which processor it's for, or `any`. */ pub arch: String, /** When its build says it was made, in seconds. pacman notes that of what's installed. */ pub date: i64, /** What the recipe hadn't said. */ pub odd: Vec<Odd> }
/// What there's to tell meanwhile.
#[derive(Debug)]
pub enum Step<'a> { /** What's said, without what a terminal would do more with than show it. */ Says(&'a [u8]), /** Its sources are being fetched: how many bytes of them have come, of how many if that's known, and how many come in a second. A file only counts once it's begun. */ Loads { have: u64, all: Option<u64>, speed: u64 }, /** They're all there, and from now on it's built. */ Builds, /** What came out is less than its recipe says or than what's installed, or its version doesn't say from which commits it is. If that's kept, it isn't taken for something new the next time, and something new isn't missed. */ Made(Note) }
/// How much has come into a folder.
struct Scale<'a> { d: &'a Path, seen: Instant, before: u64, last: u64, speed: u64, all: Option<u64> }
/// How often that's looked at.
const LOOK: Duration = Duration::from_millis(400);
impl<'a> Scale<'a> {
    fn new(d: &'a Path) -> Self { let n = weight(d); Scale { d, seen: Instant::now(), before: n, last: n, speed: 0, all: None } }
    /// `rest` is how much is still to come of what has begun.
    fn look(&mut self, rest: impl FnOnce() -> u64) -> Option<Step<'static>> {
        let time = self.seen.elapsed();
        if time < LOOK { return None; }
        let n = weight(self.d);
        let now = (n.saturating_sub(self.last) as f64 / time.as_secs_f64()) as u64;
        (self.seen, self.last, self.speed) = (Instant::now(), n, if self.speed == 0 { now } else { (self.speed * 3 + now) / 4 });
        let have = n.saturating_sub(self.before);
        // A project's repository doesn't say how large it is.
        self.all = match rest() { 0 => self.all.filter(|a| *a == have), r => Some(have + r) };
        Some(Step::Loads { have, all: self.all, speed: self.speed })
    }
}
/// Another handle for the same file, with a place in it of its own.
pub fn again(f: &File) -> std::io::Result<File> { File::open(format!("/proc/self/fd/{}", f.as_raw_fd())) }

/// Who has the keys that sources are signed with. The second one leaves out whose they are, which gpg may not take.
const KEYS: [&str; 2] = ["https://keyserver.ubuntu.com/pks/lookup?op=get&options=mr&search=0x", "https://keys.openpgp.org/vks/v1/by-fingerprint/"];
/// How many keys one recipe may name.
const RING: usize = 32;
/// What tries for minutes before it says that there's no network. meson does, for each project it wants.
const SILENT: [&str; 1] = ["subprojects download"];
/// What programs say when they'd have needed one. The first is makepkg's own, about recipes that ask for their checksums there.
const ALONE: [&str; 13] = ["does not allow empty values", "Could not resolve host", "Could not resolve proxy", "Temporary failure in name resolution", "Name or service not known", "getaddrinfo", "EAI_AGAIN", "etwork is unreachable", "dial tcp", "failed to lookup address", "nodename nor servname", "UnknownHostException", "NameResolutionError"];
const FULL: [&str; 3] = ["No space left on device", "Disk quota exceeded", "Failure writing output to destination"];
/// As much is kept of the end of what it says, and of a line.
const END: usize = 64 << 10;
/// What a package may say about itself, in bytes.
const ABOUT: usize = 8 << 20;

/// What's expected to be there without being named, if something is compiled, and what just packing something takes.
const TOOLS: (&str, [&str; 2]) = ("base-devel", ["fakeroot", "binutils"]);
/// Programs that come with the first of these.
const COMPILES: [&str; 34] = ["autoconf", "autoreconf", "autoheader", "autom4te", "aclocal", "automake", "bison", "yacc", "flex", "lex", "gcc", "g++", "cc", "c++", "cpp", "groff", "troff", "nroff", "libtool", "libtoolize", "m4", "make", "patch", "pkgconf", "pkg-config", "sudo", "makeinfo", "texi2any", "install-info", "which", "debugedit", "perl", "python", "python3"];
/// What these need to be built without saying so.
pub fn unsaid<'a>(mut v: impl Iterator<Item = &'a Recipe>) -> &'static [&'static str] { if v.any(compiles) { std::slice::from_ref(&TOOLS.0) } else { &TOOLS.1 } }
fn compiles(r: &Recipe) -> bool {
    // What has to be fetched by a program of its own is no package yet.
    r.info.sources().iter().any(|s| s.contains('+')) || r.info.fetcher().is_some() || does_more(&r.pkgbuild())
}
/// Whether a PKGBUILD does more than pack what's there already, for which it takes `base-devel`. They don't name that, and it's a lot to install for nothing.
pub fn does_more(pkgbuild: &str) -> bool {
    // Only these are blanks to bash. What's a note to others could be a command to it.
    let bare = |s: &str| s.trim_matches([' ', '\t']).to_owned();
    pkgbuild.split('\n').map(bare).filter(|l| !l.starts_with('#')).any(|l| {
        let l = l.strip_prefix("function ").unwrap_or(&l);
        l.strip_prefix("build").is_some_and(|r| bare(r).starts_with(['(', '{'])) || l.split(|c: char| !c.is_ascii_alphanumeric() && !"_+-".contains(c)).any(|w| COMPILES.contains(&w.trim_start_matches(['-', '+'])))
    })
}
fn wants_network(r: &Recipe) -> bool { r.info.fetcher().is_some() || { let s = r.pkgbuild(); SILENT.iter().any(|c| s.contains(c)) } }
fn is_signed(s: &str) -> bool {
    // makepkg goes by what it's called here, not there.
    let (name, url) = s.split_once("::").unwrap_or((s, s));
    let end = name.split(['?', '#']).next().unwrap_or(name);
    [".sig", ".asc", ".sign"].iter().any(|e| end.ends_with(e)) || url.contains("signed") && url.contains(['?', '#'])
}
/// Why makepkg didn't go on, by what it says. `lost` if something couldn't be reached.
fn failed(out: &str, lost: bool, base: &str) -> Fail {
    let has = |s: &str| out.contains(s);
    let why = if FULL.iter().any(|s| has(s)) { return Fail::Space } else if has("PGP signatures could not be verified") { Why::Signature } else if has("did not pass the validity check") { Why::Sums } else if has(" is not a clone of ") { Why::Sources }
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
        for (n, b) in rest.iter().zip(web::get(&rest.iter().map(|n| format!("{at}{}", names[*n])).collect::<Vec<_>>(), room, stop, None)) { got[*n] = b.ok(); }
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
    // Which one a project is at only shows now, and that's no surprise.
    let other = (!r.is_moving() && l.version != r.info.version).then(|| Odd::Version(r.info.version.clone()));
    let mut v: Vec<Odd> = other.into_iter().chain(script.filter(|s| !r.files.iter().any(|f| f.bytes == *s)).map(Odd::Script)).collect();
    // A library of python's has the version of the one there is in its name.
    let plain = |s: &str| { let n = wish(s).0; n.split_once(".so").map_or_else(|| n.to_owned(), |(a, b)| format!("{}.so{b}", a.replace(|c: char| c.is_ascii_digit(), ""))) };
    for (k, w) in info.lines().filter_map(|l| l.split_once(" = ")) {
        let (key, new) = match k { "replaces" => (k, Odd::Replaces(clean(w))), "provides" => (k, Odd::Provides(clean(w))), _ => continue };
        if !r.info.of(&l.name, key).iter().any(|s| plain(s) == plain(w)) && !v.contains(&new) { v.push(new); }
    }
    v
}

impl Plan {
    /// Builds the packages of one part, which are added to `built`. All parts before it have to be built already, and if it isn't shut in, they have to be installed. Not for root, whom makepkg refuses.
    pub fn build(&self, n: usize, built: &mut Vec<Built>, o: &Options, stop: &AtomicBool, tell: &mut dyn FnMut(Step)) -> Result<(), Fail> {
        let part = &self.aur[n];
        if self.sandbox && !o.sandbox { return Err(Fail::Sandbox); }
        let needs = part.recipe.info.needs(&part.names());
        if let Some(p) = self.aur[..n].iter().find(|p| p.packages.iter().any(|q| needs.iter().any(|d| p.recipe.info.serves(&q.0, d)) && !built.iter().any(|b| b.local.name == q.0))) { return Err(Fail::Build { base: part.recipe.base.clone(), why: Why::Needs(p.recipe.base.clone()) }); }
        let begun = now();
        let made = make(&part.recipe, &part.names(), built, &Options { sandbox: self.sandbox, ..o.clone() }, stop, tell);
        if stop.load(Relaxed) { return Err(Fail::Stopped); }
        let ((made, from), said, mut old) = (made?, &part.recipe.info.version, None);
        for (b, why) in made.iter().map(|b| (b, self.why(b))).filter(|b| b.1 != For::Build) {
            let (v, has) = (&b.local.version, installed(&b.local.name).filter(|h| is_behind(&b.local.version, h)));
            let from = if b.local.name.ends_with(GIT) && fresh::commit(v).is_none() { from.clone() } else { vec![] };
            if has.is_some() || is_behind(v, said) || !from.is_empty() { tell(Step::Made(Note { date: b.date, from, ..Note::new(&b.local.name, said, v, begun) })); }
            // Nothing goes back to an older version unless it's to be built whatever it is.
            if let Some(has) = has && !(self.rebuild && why == For::Asked) { old.get_or_insert(Why::Older { name: b.local.name.clone(), made: v.clone(), has }); }
        }
        if let Some(why) = old { return Err(Fail::Build { base: part.recipe.base.clone(), why }); }
        built.extend(made);
        Ok(())
    }
    /// What a package is there for.
    pub fn why(&self, b: &Built) -> For { self.aur.iter().filter(|p| p.recipe.base == b.base).flat_map(|p| &p.packages).find(|n| n.0 == b.local.name).map_or(For::Build, |n| n.1) }
}
/// Where what's fetched for a recipe is kept. What was shut in could have left something there for git to run, so what isn't has a place of its own.
fn place(o: &Options, base: &str) -> Option<PathBuf> { o.keep_sources.then(|| o.cache.join(if o.sandbox { "sources" } else { "sources-open" }).join(base)) }
/// Keeps of a folder what the recipe names, and that's only if nobody else has put it there meanwhile.
fn keep(from: &Path, to: &Path, r: &Recipe) {
    let all = r.info.sources();
    for e in fs::read_dir(from).into_iter().flatten().flatten() {
        let n = e.file_name();
        // What hasn't come to its end yet, and what makepkg calls something else than it's called there.
        let n = n.to_str().map(|n| [".part", ".fossil"].iter().find_map(|e| n.strip_suffix(e)).unwrap_or(n));
        if !n.is_some_and(|n| all.iter().any(|s| s.contains(n))) { remove(&e.path()); }
    }
    if let Some(p) = to.parent() && fs::create_dir_all(p).is_ok() { fs::rename(from, to).ok(); }
}
fn make(r: &Recipe, names: &[&str], built: &[Built], o: &Options, stop: &AtomicBool, tell: &mut dyn FnMut(Step)) -> Result<Made, Fail> {
    let kept = place(o, &r.base);
    let mut first = true;
    loop {
        let room = Room::new(&o.cache)?;
        let from = room.path().join("from");
        // As long as it's used it's in the workroom, where nobody else has it.
        let had = first && kept.as_ref().is_some_and(|p| p.symlink_metadata().is_ok_and(|m| m.is_dir()) && fs::rename(p, &from).is_ok());
        if !had { fs::create_dir(&from)?; }
        let made = once(&room, r, names, built, o, stop, tell);
        // That may be what's wrong, so once more without it.
        if had && !stop.load(Relaxed) && matches!(made, Err(Fail::Build { why: Why::Sources | Why::Sums | Why::Signature, .. })) { first = false; continue; }
        if let Some(p) = &kept && !matches!(made, Err(Fail::Space)) { keep(&from, p, r); }
        return made;
    }
}
/// What came out, and the commits of the projects it was made from, if all are known.
type Made = (Vec<Built>, Vec<String>);
fn once(room: &Room, r: &Recipe, names: &[&str], built: &[Built], o: &Options, stop: &AtomicBool, tell: &mut dyn FnMut(Step)) -> Result<Made, Fail> {
    let (d, shut) = (room.path(), o.sandbox);
    fs::create_dir(d.join("recipe"))?;
    r.write(&d.join("recipe"))?;
    File::create(d.join("pacman.conf"))?.write_all(b"[options]\nArchitecture = auto\n")?;
    keys(d, r, shut, room, stop)?;
    let mut shown = Plain::default();
    let (mut own, mut with) = (vec!["--nocheck"], false);
    let from = d.join("from");
    let mut loads = r.info.sources().iter().any(|s| s.contains("://")).then(|| Scale::new(&from));
    if shut && let Some(mut scale) = loads.take() {
        let mut ear = Ear::default();
        let run = Run::new(d, true, &o.theirs)?;
        // Whatever is signed is checked when it's built. It would warn about that also if there's nothing.
        let how: &[&str] = if r.info.sources().iter().any(|s| is_signed(s)) { &["--verifysource", "--skippgpcheck"] } else { &["--verifysource"] };
        let (ok, lost) = run.makepkg(false, true, how, stop, &mut |b| {
            if !b.is_empty() { ear.hear(b); tell(Step::Says(&shown.pass(b))); }
            if let Some(s) = scale.look(|| run.rest()) { tell(s); }
        })?;
        if stop.load(Relaxed) { return Err(Fail::Stopped); }
        if !ok { return Err(failed(&ear.text(), lost, &r.base)); }
        // It has what it needs of a project, and what's built is what was fetched.
        own.push("--holdver");
    }
    if shut { with = lay(d, r.info.needs(names), built)?; }
    if loads.is_none() { tell(Step::Builds); }
    let mut net = !shut || wants_network(r);
    let run = loop {
        let run = Run::new(d, shut, &o.theirs)?;
        let (mut ear, this) = (Ear::default(), AtomicBool::new(false));
        let mut asks = false;
        let over = AtomicBool::new(false);
        let (ok, lost) = std::thread::scope(|s| {
            // It's to stop for one reason or the other.
            let watch = s.spawn({ let (over, this) = (&over, &this); move || while !over.load(Relaxed) { if stop.load(Relaxed) { this.store(true, Relaxed); } std::thread::park_timeout(std::time::Duration::from_millis(100)); } });
            // Some try again and again before they give up, so that's seen as soon as it's said.
            let r = run.makepkg(with, net && shut, &own, &this, &mut |b| {
                if !b.is_empty() { if ear.hear(b) && !net { asks = true; this.store(true, Relaxed); } tell(Step::Says(&shown.pass(b))); }
                // Not shut in, it's all done at once. That's what makepkg says after the last source.
                if loads.is_some() && String::from_utf8_lossy(b).contains("==> Extracting sources") { loads = None; tell(Step::Builds); }
                if let Some(s) = loads.as_mut().and_then(|l| l.look(|| run.rest())) { tell(s); }
            });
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
        let of = |k: &str| info.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(" = "));
        let arch = of("arch").filter(|a| !a.is_empty() && a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).unwrap_or("any").to_owned();
        v.push(Built { base: r.base.clone(), size: file.metadata()?.len(), sum: sum_of(again(&file)?)?, arch, date: of("builddate").and_then(|d| d.parse().ok()).unwrap_or(0), odd: odd(r, &local, &info, script), local, file });
    }
    if let Some(n) = names.iter().find(|n| !v.iter().any(|b| b.local.name == **n)) { return Err(bad(Why::Lacks((*n).into()))); }
    Ok((v, r.info.states().iter().take(PROJECTS).map(|(n, (_, what))| commit(&from, n, what)).collect::<Option<_>>().unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::File as Text;
    use crate::recipe::tests::{made, recipe};
    #[test]
    fn what_it_says() {
        assert_eq!(["a.tar.gz.sig", "https://a/b.asc?raw=1", "Release.sig::http://a/Release.gpg", "p::git+https://x/p#tag=1?signed", "a.tar", "signed.tar", "x::https://a/b.asc"].map(is_signed), [true, true, true, true, false, false, false]);
        let why = |w| Fail::Build { base: "a".into(), why: w };
        for (s, lost, f) in [("curl: (6) Could not resolve host: x\n==> ERROR: Failure while downloading https://x", false, Fail::Offline), ("==> ERROR: Failure while downloading x", true, Fail::Offline), ("==> ERROR: Failure while downloading x", false, why(Why::Sources)), ("==> ERROR: A failure occurred in build().", true, why(Why::Failed)), ("cc: No space left on device", false, Fail::Space), ("==> ERROR: /x/a is not a clone of https://y/a", false, why(Why::Sources)), ("==> ERROR: One or more files did not pass the validity check!", false, why(Why::Sums)), ("==> ERROR: One or more PGP signatures could not be verified!", false, why(Why::Signature))] { assert_eq!(failed(s, lost, "a"), f, "{s}"); }
        let mut e = Ear::default();
        assert!(!e.hear(b"a\nCould not res") && e.hear(b"olve host") && e.hear(b"\nb") && !e.hear(b"\nc\n"));
        for _ in 0..100 { e.hear(&[b'x'; 9000]); }
        assert!(e.all.len() <= END * 2 + 9000 && !e.hear(b"\n") && e.hear(b"getaddrinfo"));
    }
    #[test]
    fn what_is_needed_without_being_named() {
        let of = |build: &str, more: &str| { let mut r = recipe("a", more); r.files.iter_mut().find(|f| f.path == "PKGBUILD").unwrap().bytes = build.into(); compiles(&r) };
        for s in ["build() {\n :\n}", "function build {\n :\n}", "  build () { :; }", "prepare() {\n  patch -Np1 -i ../a.patch\n}", "package() {\n  x=$(which a)\n}", "package() { make DESTDIR=\"$pkgdir\" install; }", "package() { ${CC:-cc} a.c; }", "\u{a0}# make\n"] { assert!(of(s, ""), "{s}"); }
        for s in ["# build() {\npackage() {\n  install -Dm755 a \"$pkgdir/usr/bin/a\"\n}", "_build=1\nbuilder() { :; }\npkgdesc='A makefile viewer, repatched'", "package() { bsdtar -xf data.tar.xz; }", "source=(python-a.png)", "  # make\n"] { assert!(!of(s, ""), "{s}"); }
        assert!(of("package() { :; }", "\tsource = git+https://x/a.git") && of("package() { :; }", "\tmakedepends = npm") && !of("package() { :; }", "\tsource = https://x/a.tar.gz\n\tmakedepends = jq"));
        let (a, b) = (recipe("a", ""), recipe("b", "\tsource = git+https://x/b.git"));
        assert_eq!((unsaid([&a].into_iter()), unsaid([&a, &b].into_iter())), (&["fakeroot", "binutils"][..], &["base-devel"][..]));
    }
    #[test]
    fn how_much_has_come() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("before"), [0; 1000]).unwrap();
        let mut s = Scale::new(t.path());
        fs::create_dir_all(t.path().join("a.git/objects")).unwrap();
        fs::write(t.path().join("a.git/objects/pack"), [0; 5000]).unwrap();
        std::os::unix::fs::symlink("/usr", t.path().join("link")).unwrap();
        assert!(s.look(|| 0).is_none());
        s.seen -= Duration::from_secs(5);
        assert!(matches!(s.look(|| 3000), Some(Step::Loads { have: 5000, all: Some(8000), speed: 900..=1000 })));
        // All of it is there, or something else has begun.
        for (n, all) in [(8000, Some(8000)), (8000, Some(8000)), (9000, None)] { fs::write(t.path().join("a.git/objects/pack"), vec![0; n]).unwrap(); s.seen -= Duration::from_secs(5); assert!(matches!(s.look(|| 0), Some(Step::Loads { all: a, .. }) if a == all)); }
    }
    #[test]
    fn what_has_a_network_at_once() {
        let of = |tool: &str, build: &str| { let mut r = recipe("a", &format!("\tmakedepends = {tool}")); r.files.iter_mut().find(|f| f.path == "PKGBUILD").unwrap().bytes = build.into(); wants_network(&r) };
        assert_eq!([of("cargo", ""), of("meson", "meson subprojects download"), of("meson", "arch-meson . build"), of("git", "")], [true, true, false, false]);
    }
    #[test]
    fn what_a_recipe_has_not_said() {
        let r = recipe("a", "\tprovides = libboost_mpi_python.so\n\tprovides = b=1");
        let i = "pkgname = a\npkgver = 2-1\n";
        assert_eq!(odd(&r, &local(i).unwrap(), i, None), [Odd::Version("1-1".into())]);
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

    #[test]
    fn what_is_kept() {
        let t = tempfile::tempdir().unwrap();
        let r = recipe("a", "\tsource = a-2.tar.gz::https://x/v2.tar.gz\n\tsource = git+https://x/tool.git#branch=main\n\tsource = fix.patch\n\tsource_x86_64 = https://x/a.bin");
        let (from, to) = (t.path().join("from"), t.path().join("sources/a"));
        let fill = || { for f in ["tool/objects/x", "a-2.tar.gz", "a.bin.part", "a-1.tar.gz", "other/x"] { let f = from.join(f); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, "1").unwrap(); } std::os::unix::fs::symlink("/usr", from.join("link")).unwrap(); };
        let list = || { let mut v: Vec<String> = fs::read_dir(&to).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); v.sort(); v.join(" ") };
        fill();
        keep(&from, &to, &r);
        assert_eq!((list(), from.exists()), ("a-2.tar.gz a.bin.part tool".into(), false));
        // Somebody else was faster.
        fs::write(to.join("theirs"), "").unwrap();
        fill();
        keep(&from, &to, &r);
        assert!(list().contains("theirs") && from.exists());
        let o = Options { keep_sources: true, sandbox: true, ..Options::new(t.path().into()) };
        assert_eq!((place(&o, "a"), place(&Options { sandbox: false, ..o.clone() }, "a"), place(&Options { keep_sources: false, ..o.clone() }, "a")), (Some(to.clone()), Some(t.path().join("sources-open/a")), None));
    }

    // From here on packages are really built, in a system that was made for it, as a user made for it.
    const MINE: &str = "nobody else's business";
    /// Once more, and this time with a network, as if it had to be.
    const AGAIN: &str = "[[ -n $https_proxy ]] || { echo 'Could not resolve host: x'; sleep 60; }";
    const PLAIN: &str = "pkgbase = a\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\npkgname = a\n";
    fn home() -> std::path::PathBuf {
        assert!(std::env::var_os("SIMAUR_BOX").is_some(), "only in a system made for that");
        let h = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        for d in [".ssh", "Documents"] { fs::create_dir_all(h.join(d)).unwrap(); }
        for f in [".ssh/id_ed25519", "Documents/mine"] { fs::write(h.join(f), MINE).unwrap(); }
        h
    }
    fn hostile(body: &str, more: &str) -> Recipe { made(PLAIN, &format!("pkgname=a; pkgver=1; pkgrel=1; arch=(any)\n{more}\nbuild() {{\ntrap - ERR; set +Ee\n{body}\n:\n}}\npackage() {{ install -Dm644 /dev/null \"$pkgdir/usr/share/a\"; }}\n")) }
    /// What came out of it, and all it said.
    fn tried(r: &Recipe, names: &[&str], before: &[Built], shut: bool) -> (Result<Vec<Built>, Fail>, String) {
        let d = tempfile::tempdir_in(home()).unwrap();
        let o = Options { vaur: false, sandbox: shut, ..Options::new(d.path().join("cache")) };
        let mut log = vec![];
        let b = make(r, names, before, &o, &AtomicBool::new(false), &mut |s| if let Step::Says(b) = s && log.len() < 1 << 20 { log.extend_from_slice(b) });
        // Nothing stays behind of any of them.
        assert_eq!(fs::read_dir(&o.cache).unwrap().count(), 0);
        (b.map(|b| b.0), String::from_utf8_lossy(&log).into_owned())
    }

    /// A recipe that looks for what it shouldn't see, and makes two packages.
    #[test]
    #[ignore = "builds packages: only in a system made for that"]
    fn it_sees_nothing_of_ours() {
        let build = r#"pkgbase=two; pkgname=(two two-more); pkgver=1; pkgrel=1; arch=(any)
build() { ls -A /home /root /run 2>/dev/null | grep . && return 1; [[ -x $startdir/run.sh && -r /etc/os-release ]] || return 1; getent hosts example.org && return 1; python3 - <<'X'
import socket
try: socket.socket(socket.AF_UNIX).connect("\0simaur-test-server")
except OSError: raise SystemExit(0)
raise SystemExit(1)
X
}
package_two() { install -Dm644 /dev/null "$pkgdir/usr/share/two"; }
package_two-more() { install -Dm644 /dev/null "$pkgdir/usr/share/two-more"; }
"#;
        let mut r = made("pkgbase = two\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\npkgname = two\n\npkgname = two-more\n", build);
        r.files.push(Text { path: "run.sh".into(), bytes: b"#!/bin/sh\n".to_vec(), runs: true });
        // As X does it, for programs that know no path.
        let _server = { use std::os::linux::net::SocketAddrExt; std::os::unix::net::UnixListener::bind_addr(&std::os::unix::net::SocketAddr::from_abstract_name("simaur-test-server").unwrap()).unwrap() };
        let (b, log) = tried(&r, &["two-more", "two"], &[], true);
        assert!(b.as_ref().is_ok_and(|b| b.len() == 2), "{b:?}\n{log}");
        assert_eq!(tried(&r, &["two", "other"], &[], true).0.unwrap_err(), Fail::Build { base: "two".into(), why: Why::Lacks("other".into()) });
        // Only once it says that it can't do without does it get a network, and then still nobody else's servers.
        r.files.iter_mut().find(|f| f.path == "PKGBUILD").unwrap().bytes = build.replace("getent hosts example.org && return 1;", "[[ -n $https_proxy ]] || { echo 'Could not resolve host: x'; sleep 100; return 1; };").into();
        let since = Instant::now();
        let (b, log) = tried(&r, &["two"], &[], true);
        assert!(b.is_ok() && since.elapsed() < Duration::from_secs(60), "{b:?}\n{log}");
    }
    /// Whatever is replaced by a link to somewhere else leads nowhere.
    #[test]
    #[ignore = "builds packages: only in a system made for that"]
    fn it_leads_nowhere() {
        let h = home();
        let at = h.display();
        let all = [
            format!("rm -rf /build/pacman.conf; ln -s {at} /build/pacman.conf"), format!("rm -rf /build/to; ln -s {at}/Documents /build/to"), format!("rm -rf /build/work/* /build/work; ln -s {at}/Documents /build/work"), format!("rm -rf /build/home; ln -s {at}/Documents /build/home"),
            format!("rm -rf /build/from; ln -s {at}/Documents /build/from"), format!("mkdir -p /build/with; ln -s {at} /build/with/usr; ln -s {at} /build/with/opt"), format!("mkdir -p /build/with/usr; ln -s {at} /build/with/usr/share; ln -s {at} /build/with/usr/mine"),
            format!("ln -s {at}/.ssh/id_ed25519 /build/to/a-1-1-any.pkg.tar.zst"), format!("rm -rf /build/recipe; ln -s {at} /build/recipe"), format!("ln -s {at} \"$HOME/x\"; ln -s {at}/Documents /build/to/x; ln -s {at}/Documents /tmp/x"),
        ];
        for what in &all {
            for body in [format!("{what}\n{AGAIN}"), format!("{AGAIN}\n{what}")] {
                let look = "cat /etc/pacman.conf /etc/pacman.conf/.ssh/* /usr/*/.ssh/* /opt/.ssh/* /build/*/.ssh/* /build/*/mine /usr/mine/* 2>&1; ls -la /etc/pacman.conf /build/* /proc/self/fd";
                let (_, log) = tried(&hostile(&format!("{look}\n{body}\n{look}"), ""), &["a"], &[], true);
                assert!(!log.contains(MINE), "{body}\n{log}");
                for f in [".ssh/id_ed25519", "Documents/mine"] { assert_eq!(fs::read_to_string(h.join(f)).ok().as_deref(), Some(MINE), "{body}\n{log}"); }
            }
        }
    }
    /// A package that others are built with can have links in the places where the system has folders.
    #[test]
    #[ignore = "builds packages: only in a system made for that"]
    fn it_leads_nowhere_for_others_either() {
        let at = home().display().to_string();
        for n in ["usr/share", "usr/evil", "opt", "usr/lib", "usr"] {
            let r = made(PLAIN, &format!("pkgname=a; pkgver=1; pkgrel=1; arch=(any)\npackage() {{ install -d \"$pkgdir/$(dirname {n})\"; rm -rf \"$pkgdir/{n}\"; ln -s {at} \"$pkgdir/{n}\"; }}\n"));
            let (first, log) = tried(&r, &["a"], &[], true);
            let first = first.unwrap_or_else(|e| panic!("{e:?} {log}"));
            let mut next = hostile(&format!("cat /{n}/.ssh/id_ed25519 /usr/*/.ssh/id_ed25519"), "depends=(a)");
            next.info = crate::Info::read("pkgbase = b\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\tdepends = a\n\npkgname = a\n").unwrap();
            let (b, log) = tried(&next, &["a"], &first, true);
            assert!(!log.contains(MINE), "{n} {b:?}\n{log}");
        }
    }
    /// Nothing goes on in there once it's said to be over, and what was looked at stays what it was.
    #[test]
    #[ignore = "builds packages: only in a system made for that"]
    fn it_leaves_nobody_behind() {
        let cache = home().join(".cache/left");
        let stay = "for i in 1 2 3; do setsid bash -c 'exec -a simaur-left-behind bash -c \"sleep .1; while :; do for f in $PKGDEST/*.pkg.tar.zst; do [ -f \\$f ] && echo more >> \\$f && touch $SRCDEST/left; done; done\"' < /dev/null > /dev/null 2>&1 & disown; done";
        let left = || fs::read_dir("/proc").unwrap().flatten().filter(|e| fs::read(e.path().join("cmdline")).is_ok_and(|c| c.starts_with(b"simaur-left-behind"))).count();
        for shut in [true, false] {
            for body in [stay.to_owned(), format!("{stay}\n{}", if shut { AGAIN } else { "" }), format!("{stay}\nexit 1")] {
                let (b, log) = tried(&hostile(&body, ""), &["a"], &[], shut);
                assert_eq!(left(), 0, "{body}\n{log}");
                if let Ok(v) = &b { std::thread::sleep(Duration::from_millis(300)); assert_eq!(sum_of(again(&v[0].file).unwrap()).as_ref(), Ok(&v[0].sum), "{body}\n{log}"); }
            }
            // Nor once it was stopped.
            let stop = AtomicBool::new(false);
            let r = hostile(&format!("{stay}\necho here; sleep 60"), "");
            let b = make(&r, &["a"], &[], &Options { vaur: false, sandbox: shut, ..Options::new(cache.clone()) }, &stop, &mut |s| if let Step::Says(b) = s && String::from_utf8_lossy(b).lines().any(|l| l == "here") { stop.store(true, Relaxed); });
            assert!(b.is_err() && left() == 0 && fs::read_dir(&cache).unwrap().count() == 0);
        }
    }
    /// What isn't the package that was asked for isn't taken for it, whatever it is, and none of it takes for ever.
    #[test]
    #[ignore = "builds packages: only in a system made for that"]
    fn it_only_takes_what_was_asked_for() {
        for shut in [true, false] {
            let tried = |r: &Recipe| tried(r, &["a"], &[], shut);
            // Beside the real one, before and after it by name.
            for body in ["mkfifo $PKGDEST/a-0-1-any.pkg.tar.zst $PKGDEST/a-9-1-any.pkg.tar.zst", "mkdir $PKGDEST/a-0-1-any.pkg.tar.zst", "truncate -s 7E $PKGDEST/a-0-1-any.pkg.tar.zst; truncate -s 7E $PKGDEST/a-2-1-any.pkg.tar.zst", "head -c 5000 /dev/urandom > $PKGDEST/a-0-1-any.pkg.tar.zst", "ln -s /dev/zero $PKGDEST/a-0-1-any.pkg.tar.zst", "touch $PKGDEST/$'a-0\\n-1-any.pkg.tar.zst' $PKGDEST/$'a-\\xff-1-any.pkg.tar.zst'",
                "yes | head -c 300M", "head -c 300M /dev/zero"] {
                let t = Instant::now();
                let (b, log) = tried(&hostile(body, ""));
                let v = b.unwrap_or_else(|e| panic!("{body} {e:?}\n{log}"));
                assert!(v.len() == 1 && v[0].local.version == "1-1" && t.elapsed() < Duration::from_secs(40), "{body} {:?} {:?}\n{log}", v[0], t.elapsed());
            }
            // With so many in the way it isn't looked for for ever.
            let (b, _) = tried(&hostile("for i in {2..20000}; do : > $PKGDEST/a-$i-1-any.pkg.tar.zst; done", ""));
            assert!(b.map_or_else(|e| matches!(e, Fail::Build { .. }), |b| b[0].local.version == "1-1"));
            // What the recipe didn't say is told, but for what it can't be together with.
            for (body, more, want) in [("", "replaces=(linux)", vec![Odd::Replaces("linux".into())]), ("", "conflicts=(linux)", vec![]), ("", "provides=(sudo sudo)", vec![Odd::Provides("sudo".into())]), ("echo 'post_install() { id; }' > \"$startdir/x.install\"", "install=x.install", vec![Odd::Script(b"post_install() { id; }\n".to_vec())])] {
                let mut r = hostile(body, more);
                // makepkg wants to see it before it begins.
                if more.starts_with("install") { r.files.push(Text { path: "x.install".into(), bytes: b"# later\n".to_vec(), runs: false }); }
                let (b, log) = tried(&r);
                assert_eq!(b.unwrap_or_else(|e| panic!("{body} {more} {e:?}\n{log}"))[0].odd, want, "{body} {more}");
            }
            // In its place: it has to be what was asked for.
            for (body, more) in [("", "pkgname=other"), ("rm -f $PKGDEST/*; mkfifo $PKGDEST/a-1-1-any.pkg.tar.zst", "PKGEXT=.pkg.tar")] {
                let (b, log) = tried(&hostile(body, more));
                assert!(b.is_err(), "{body} {more}\n{log}");
            }
        }
    }
    /// With a network it gets to the internet, and to nobody on this computer or beside it.
    #[test]
    #[ignore = "builds a package and needs the internet: only in a system made for that"]
    fn it_only_reaches_the_internet() {
        let l = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        l.set_nonblocking(true).unwrap();
        let port = l.local_addr().unwrap().port();
        let own = "$(python3 -c 'import socket; s=socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.connect((\"192.0.2.1\", 9)); print(s.getsockname()[0])')";
        let body = format!("{AGAIN}\nfor h in 127.0.0.1 localhost 0.0.0.0 10.0.0.1 192.168.1.1 {own} {}; do for p in '' '-x http://127.0.0.1:3128'; do for s in http https; do curl -sSf -m 5 $p $s://$h:{port}/ && echo reached; done; done; done\ncurl -sSf https://archlinux.org/ > /dev/null && echo well\ncurl -sSf http://archlinux.org/ -o /dev/null && echo plain\ngit ls-remote -q https://aur.archlinux.org/simaur-no-such.git; git ls-remote https://github.com/libarchive/libarchive.git HEAD | grep -q HEAD && echo git",
            std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| { s.connect("192.0.2.1:9")?; s.local_addr() }).map_or(String::new(), |a| a.ip().to_string()));
        let (b, log) = tried(&hostile(&body, ""), &["a"], &[], true);
        assert!(b.is_ok() && !log.contains("reached") && ["well", "plain", "git"].iter().all(|w| log.lines().any(|l| l == *w)), "{log}");
        assert!(l.accept().is_err());
    }
    /// Whatever it leaves is gone afterwards, which `tried` looks for.
    #[test]
    #[ignore = "builds packages: only in a system made for that"]
    fn it_can_be_cleaned_up() {
        for (shut, d) in [(true, "$BUILDDIR"), (true, "$HOME"), (true, "$SRCDEST"), (true, "$PKGDEST"), (true, "/tmp"), (false, "$BUILDDIR"), (false, "$HOME"), (false, "$PKGDEST")] {
            let (b, log) = tried(&hostile(&format!("mkdir -p {d}; python3 - {d} <<'X'\nimport os,sys\nos.chdir(sys.argv[1])\nfor i in range(6000): os.mkdir('d'); os.chdir('d')\nX\nmkdir -p {d}/x/y; touch {d}/x/y/z; chmod 0 {d}/x/y; chmod 500 {d}/x"), ""), &["a"], &[], shut);
            assert!(b.is_ok(), "{d} {b:?}\n{log}");
        }
    }
    /// Without a sandbox it's still kept from becoming root, and from the user's terminal and settings.
    #[test]
    #[ignore = "builds packages: only in a system made for that"]
    fn it_gets_no_more_rights() {
        let (b, log) = tried(&hostile("grep NoNewPrivs /proc/self/status; (echo x > /dev/tty) 2>/dev/null && echo terminal; echo \"home $HOME\"; env", ""), &["a"], &[], false);
        assert!(b.is_ok() && log.contains("NoNewPrivs:\t1") && !log.contains("terminal") && !log.contains(&format!("home {}\n", home().display())) && !log.contains("SIMAUR_BOX"), "{b:?}\n{log}");
    }
    /// Signed sources are checked against the keys that come along, in a home that has no keys yet.
    #[test]
    #[ignore = "builds packages: only in a system made for that"]
    fn it_checks_who_signed() {
        let d = tempfile::tempdir().unwrap();
        let gpg = |a: &[&str]| { let o = std::process::Command::new("gpg").current_dir(d.path()).args(["--homedir", d.path().to_str().unwrap(), "--batch", "--passphrase", "", "--pinentry-mode", "loopback"]).args(a).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)); o.stdout };
        fs::write(d.path().join("a"), "what is signed").unwrap();
        gpg(&["--quick-gen-key", "Test <test@example.org>", "ed25519", "sign", "never"]);
        gpg(&["--detach-sign", "a"]);
        let list = String::from_utf8(gpg(&["--list-keys", "--with-colons"])).unwrap();
        let key = list.lines().find_map(|l| l.strip_prefix("fpr:")).unwrap().trim_matches(':').to_owned();
        let file = |n: &str, b: Vec<u8>| Text { path: n.into(), bytes: b, runs: false };
        for shut in [true, false] {
            let mut r = made(&format!("pkgbase = a\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\tsource = a\n\tsource = a.sig\n\tvalidpgpkeys = {key}\n\npkgname = a\n"), &format!("pkgname=a; pkgver=1; pkgrel=1; arch=(any); source=(a a.sig); sha256sums=(SKIP SKIP); validpgpkeys=({key})\npackage() {{ install -Dm644 a -t \"$pkgdir/usr/share/a\"; }}\n"));
            r.files.extend([file("a", fs::read(d.path().join("a")).unwrap()), file("a.sig", fs::read(d.path().join("a.sig")).unwrap()), file(&format!("keys/pgp/{key}.asc"), gpg(&["--armor", "--export"]))]);
            let (b, log) = tried(&r, &["a"], &[], shut);
            assert!(b.is_ok(), "{b:?}\n{log}");
            r.files.iter_mut().find(|f| f.path == "a").unwrap().bytes = b"something else".to_vec();
            let (b, log) = tried(&r, &["a"], &[], shut);
            assert_eq!(b.unwrap_err(), Fail::Build { base: "a".into(), why: Why::Signature }, "{log}");
        }
    }
}
