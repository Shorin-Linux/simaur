//! What of the AUR's there's a newer version of. Of what's made from the last state of a project it's asked which one that is, without fetching any of it.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::door::{self, Door};
use crate::info::Info;
use crate::json::Json;
use crate::pacman::{self, Local, noted};
use crate::plan::{Plan, make};
use crate::process::{Room, run, said};
use crate::notes::{Note, is_newer};
use crate::recipe::{Ask, Found, Known, far_git, git, is_commit};
use crate::vaur::Verdict;
use crate::web::{self, Miss, escape, within};
use crate::{Fail, Options, each};

/// How a package is called that's made from a project's last state, and how short a commit may be in a version.
pub const GIT: &str = "-git";
const COMMIT: usize = 7;
/// Of so many projects it's looked whether they have changed, if the version doesn't say from which commits something is.
pub const PROJECTS: usize = 3;
/// As many packages are looked at at once.
const ONCE: usize = 16;
/// How long a project may take to answer, a package with several of them, and all of it together. What isn't known by then isn't waited for.
const SHORT: Duration = Duration::from_secs(10);
const PART: Duration = Duration::from_secs(15);
const WHOLE: Duration = Duration::from_secs(30);
/// What a server may say, in bytes.
const SAID: usize = 1 << 20;

/// An installed package there's something newer of.
#[derive(Clone, PartialEq, Debug)]
pub struct Update { pub name: String, pub old: String, /** What its recipe says. */ pub new: String, /** The project it's made from has changed, and the version only shows once it's built. */ pub moving: bool, pub verdict: Verdict, /** The user holds it back in pacman's settings. */ pub ignored: bool }
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Updates { pub list: Vec<Update>, /** Neither a repository nor the AUR has these. */ pub missing: Vec<String>, /** Nobody could say of these whether there's a newer one. */ pub unchecked: Vec<String>, /** Why, if it was the AUR that didn't answer. */ pub why: Option<Fail>, /** VAUR was to be asked. */ pub vaur: bool }

/// What has become of the project an installed package is made from.
#[derive(Clone, PartialEq, Debug)]
pub enum State { /** It's still at what the package was made from. */ Same, /** It has changed since, and is at this commit now. */ New(String), /** That couldn't be found out, or it's none of those that are asked about. */ Unknown }
/// Asks for each of these installed packages from the AUR what has become of its project. Only for those whose names end in `-git`: the version of the others says all there is to know.
pub fn states(names: &[String], o: &Options, stop: &AtomicBool) -> Result<Vec<State>, Fail> {
    let room = Room::new(&o.cache)?;
    let (all, o) = (pacman::locals(), Options { vaur: false, ..o.clone() });
    let ask = Ask::new(&o, &room, stop)?.until(Instant::now() + WHOLE);
    let found = ask.look(&names.iter().filter(|n| n.ends_with(GIT)).map(|n| (n.clone(), n.clone())).collect::<Vec<_>>())?;
    let v: Vec<(&Local, Found)> = names.iter().filter_map(|n| Some((all.iter().find(|l| l.name == *n)?, found.get(n)?.clone()))).collect();
    let s = moved(&v, &ask);
    if stop.load(Relaxed) { return Err(Fail::Stopped); }
    Ok(names.iter().map(|n| v.iter().position(|v| v.0.name == *n).map_or(State::Unknown, |i| s[i].clone())).collect())
}

/// Looks at all that's installed and in none of pacman's repositories.
pub fn updates(o: &Options, stop: &AtomicBool) -> Result<Updates, Fail> {
    let room = Room::new(&o.cache)?;
    let (all, held) = (pacman::locals(), pacman::setting("IgnorePkg"));
    let ask = Ask::new(o, &room, stop)?.until(Instant::now() + WHOLE);
    // Those that were built here are hardly from a repository, and what takes longest is asking their projects.
    let built: Vec<(&Local, String)> = all.iter().filter(|l| l.name.ends_with(GIT) && noted(&l.name, &l.version, "VALIDATION").as_deref() == Some("none")).map(|l| (l, noted(&l.name, &l.version, "BASE").unwrap_or_else(|| l.name.clone()))).collect();
    let (own, (found, miss)) = std::thread::scope(|s| {
        s.spawn(|| by_pages(&built, &ask));
        let foreign = pacman::foreign();
        // Debugging symbols come with what they're for.
        let own: Vec<&Local> = all.iter().filter(|l| foreign.contains(&l.name) && !(l.name.ends_with("-debug") && all.iter().any(|a| l.name.strip_suffix("-debug") == Some(&a.name)))).collect();
        // VAUR may know some of them while the AUR can't be reached.
        let found = ask.seek(&own.iter().map(|l| (l.name.clone(), l.name.clone())).collect::<Vec<_>>());
        (own, found)
    });
    if found.is_empty() && let Some(f) = miss { return Err(f); }
    // By now it may be made from another recipe than the one that was looked at.
    for (l, base) in &built { if found.get(&l.name).is_some_and(|f| f.base != *base) { ask.known().moved.remove(&l.name); } }
    let mut u = Updates { vaur: o.vaur, ..Default::default() };
    let mut same = vec![];
    let put = |u: &mut Updates, l: &Local, f: &Found, moving| u.list.push(Update { name: l.name.clone(), old: l.version.clone(), new: f.version.clone(), moving, verdict: f.verdict.clone(), ignored: pacman::is_ignored(&held, &l.name) });
    for l in own { match found.get(&l.name) { Some(f) if is_newer(&f.version, l, o) => put(&mut u, l, f, l.name.ends_with(GIT)), Some(f) => same.push((l, f.clone())), None if miss.is_some() => u.unchecked.push(l.name.clone()), None => u.missing.push(l.name.clone()) } }
    for ((l, f), s) in same.iter().zip(moved(&same, &ask)) { match s { State::New(_) => put(&mut u, l, f, true), State::Unknown => u.unchecked.push(l.name.clone()), State::Same => {} } }
    if stop.load(Relaxed) { return Err(Fail::Stopped); }
    if !u.unchecked.is_empty() { let page = ask.known().no_page; u.why = miss.or_else(|| page.map(|m| ask.missed(m, &o.aur))); }
    u.list.sort_by(|a, b| a.name.cmp(&b.name));
    u.missing.sort();
    u.unchecked.sort();
    Ok(u)
}
impl Updates {
    /// Works out all it takes to update these of them. Those that can't be are left out.
    pub fn plan(&self, names: &[String], o: &Options, stop: &AtomicBool) -> Result<Plan, Fail> { make(names, true, o, stop) }
    pub fn json(&self) -> Json {
        [("format", 1u64.into()), ("vaur", self.vaur.into()), ("updates", self.list.iter().map(|u| {
            let (danger, why) = u.verdict.danger();
            [("name", (&u.name).into()), ("old", (&u.old).into()), ("new", (&u.new).into()), ("moving", u.moving.into()), ("ignored", u.ignored.into()), ("verdict", u.verdict.name().into()), ("danger", u64::from(danger).into()), ("reason", why.into())].into()
        }).collect::<Vec<_>>().into()), ("missing", self.missing.iter().map(Json::from).collect::<Vec<_>>().into()), ("unchecked", self.unchecked.iter().map(Json::from).collect::<Vec<_>>().into()), ("aur_error", self.why.as_ref().map_or(Json::Null, Fail::json))].into()
    }
}

/// What has become of the project each is made from. The version of those that aren't made from one says all there is to know.
pub fn moved(v: &[(&Local, Found)], ask: &Ask) -> Vec<State> {
    let new = |k: &Known| -> Vec<&(&Local, Found)> { v.iter().filter(|v| v.0.name.ends_with(GIT) && !k.moved.contains_key(&v.0.name)).collect() };
    let asked: Vec<(&Local, String)> = { let k = ask.known(); new(&k).into_iter().filter(|v| !k.pageless.contains(&v.1.base)).map(|v| (v.0, v.1.base.clone())).collect() };
    by_pages(&asked, ask);
    // Not every AUR has such pages, but all of them have the recipes.
    let rest = new(&ask.known());
    let infos = ask.fetch(&rest.iter().map(|v| v.1.clone()).collect::<Vec<_>>());
    by_infos(&rest.iter().zip(infos).map(|(v, r)| (v.0, r.ok().map(|r| r.info.clone()))).collect::<Vec<_>>(), ask);
    let k = ask.known();
    v.iter().map(|(l, _)| k.moved.get(&l.name).cloned().unwrap_or(State::Same)).collect()
}
/// Finds that out for those of which the AUR shows what's in their recipes, by the names of these. One that only has too much to do isn't asked for more.
fn by_pages(v: &[(&Local, String)], ask: &Ask) {
    let infos = web::get(&v.iter().map(|v| format!("{}/cgit/aur.git/plain/.SRCINFO?h={}", ask.o.aur, escape(&v.1))).collect::<Vec<_>>(), ask.room, ask.stop, Some(ask.end.unwrap_or_else(|| Instant::now() + WHOLE)));
    let mut all = vec![];
    for ((l, base), b) in v.iter().zip(infos) {
        match b.map(|b| Info::read(&String::from_utf8_lossy(&b))) {
            Ok(Some(i)) => all.push((*l, Some(i))),
            Ok(None) | Err(Miss::Gone) => { ask.known().pageless.insert(base.clone()); }
            Err(m) => { ask.known().no_page = Some(m); all.push((*l, None)); }
        }
    }
    by_infos(&all, ask);
}
fn by_infos(v: &[(&Local, Option<Info>)], ask: &Ask) {
    let end = ask.end.unwrap_or_else(|| Instant::now() + WHOLE);
    let new = each(v, ONCE, &|(l, i)| i.as_ref().and_then(|i| state(l, i, ask, end.min(Instant::now() + PART))).unwrap_or(State::Unknown));
    ask.known().moved.extend(v.iter().map(|v| v.0.name.clone()).zip(new));
}
fn state(l: &Local, i: &Info, ask: &Ask, end: Instant) -> Option<State> {
    let v = i.moving();
    // As with the others it's all in the version, unless there's one that can't be asked.
    if v.is_empty() { return (!i.is_beyond()).then_some(State::Same); }
    // It may have been built since, and wasn't newer.
    let last_time = Note::of(l, ask.o);
    let known: Vec<&str> = std::iter::once(&l.version).chain(last_time.as_ref().map(|n| &n.made)).flat_map(|v| commits(v)).collect();
    // It has several of them, or none is in the version it had last: then it's by when the last change was made.
    if commits(last_time.as_ref().map_or(&l.version, |n| &n.made)).next().is_none() {
        let (built, v) = (noted(&l.name, &l.version, "BUILDDATE")?.parse::<i64>().ok()?, &v[..v.len().min(PROJECTS)]);
        // If that's what was built last, it's known what it's from.
        if let Some(n) = last_time.as_ref().filter(|n| n.tells(l, built) && n.from.len() == v.len()) { return by_from(v.iter().map(|(u, at)| head(u, at, ask, end)), &n.from); }
        return by_time(v.iter().map(|(u, at)| last(u, at, ask, end)), built.max(last_time.filter(|n| n.is_behind(l, built)).map_or(0, |n| n.time)));
    }
    // One of them is the one that's in the version, mostly the first. There may be more than a hundred.
    by_commit(v.iter().take(12).map(|(u, at)| head(u, at, ask, end)), &known)
}
/// It's the same as long as each is still at the commit it was at. One that couldn't be asked might not be.
fn by_from(v: impl Iterator<Item = Option<String>>, from: &[String]) -> Option<State> {
    let mut all = true;
    for (c, f) in v.zip(from) { match c { Some(c) if c != *f => return Some(State::New(c)), Some(_) => {} None => all = false } }
    all.then_some(State::Same)
}
/// The same by when the last change of each was made, which isn't when others could see it.
fn by_time(v: impl Iterator<Item = Option<(String, i64)>>, built: i64) -> Option<State> {
    let mut all = true;
    for c in v { match c { Some((c, t)) if t > built => return Some(State::New(c)), Some(_) => {} None => all = false } }
    all.then_some(State::Same)
}
/// One that couldn't be asked might be the one.
fn by_commit(v: impl Iterator<Item = Option<String>>, known: &[&str]) -> Option<State> {
    let (mut all, mut first) = (true, None);
    for c in v { match c { Some(c) if known.iter().any(|o| c.starts_with(o)) => return Some(State::Same), Some(c) => first = first.or(Some(c)), None => all = false } }
    first.filter(|_| all).map(State::New)
}
/// The commit a package was made from, as far as its version says that.
pub fn commit(version: &str) -> Option<&str> { commits(version).next() }
/// What in a version can only be a commit. One that's all digits may be a day as well.
fn commits(version: &str) -> impl Iterator<Item = &str> {
    version.split(|c: char| !c.is_ascii_alphanumeric()).map(|w| w.strip_prefix('g').unwrap_or(w)).filter(|w| w.len() >= COMMIT && w.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && w.bytes().any(|b| b.is_ascii_alphabetic()))
}
/// How git asks somebody a recipe names. If it can be, it's kept from everything but the internet.
const FAR: [&str; 12] = ["-c", "protocol.allow=never", "-c", "protocol.https.allow=always", "-c", "credential.helper=", "-c", "http.userAgent=simaur", "-c", "http.lowSpeedLimit=100", "-c", "http.lowSpeedTime=20"];
fn far(room: &Room, args: &[&str], shut: bool) -> Option<(std::process::Command, Option<Door>)> {
    let args = [&FAR[..], args].concat();
    if !shut { return Some((far_git(room.path(), &args), None)); }
    let mut c = git(room.path(), &args);
    c.envs(door::told());
    let d = Door::new(&mut c).ok()?;
    Some((c, Some(d)))
}
/// How long that may still take, if there's any time left.
fn left(end: Instant) -> Option<Duration> { Some(within(SHORT, Some(end))).filter(|t| !t.is_zero()) }
/// Which commit that is now.
fn head(url: &str, at: &str, ask: &Ask, end: Instant) -> Option<String> {
    let time = left(end)?;
    let (mut c, _door) = far(ask.room, &["ls-remote", "-q", "--", url, at], ask.o.sandbox)?;
    let s = String::from_utf8_lossy(&said(&mut c, ask.stop, time, SAID)?).into_owned();
    s.lines().filter_map(|l| l.split_once('\t')).find(|l| l.1 == at).map(|l| l.0.to_owned()).filter(|c| is_commit(c))
}
/// Which one that is, and when it was made, in seconds.
fn last(url: &str, at: &str, ask: &Ask, end: Instant) -> Option<(String, i64)> {
    let time = left(end)?;
    let room = Room::new(&ask.o.cache).ok()?;
    run(&mut git(room.path(), &["init", "-q", "--bare", "--template=", "."]), ask.stop, Some(SHORT), false, &mut |_| {}).ok().filter(|ok| *ok)?;
    let (mut c, _door) = far(&room, &["fetch", "-q", "--depth=1", "--filter=tree:0", "--no-tags", "--no-write-fetch-head", "--no-auto-maintenance", "--", url, &format!("{at}:refs/heads/simaur")], ask.o.sandbox)?;
    run(&mut c, ask.stop, Some(time), false, &mut |_| {}).ok().filter(|ok| *ok)?;
    let s = String::from_utf8_lossy(&said(&mut git(room.path(), &["log", "-1", "--no-show-signature", "--format=%H %ct", "refs/heads/simaur"]), ask.stop, SHORT, 200)?).into_owned();
    let (c, t) = s.trim().split_once(' ')?;
    Some((c.to_owned(), t.parse().ok()?)).filter(|c| is_commit(&c.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_commit_in_a_version() {
        let of = |v: &str| commits(v).collect::<Vec<_>>().join(" ");
        assert_eq!((of("1.2.r5.gabcdef0-1"), of("r1520.ab12cd3-1"), of("2:0.1.0.r3.g0123456789ab-2"), of("20240101-1"), of("1.2.3-1"), of("r12.effaced-1")), ("abcdef0".into(), "ab12cd3".into(), "0123456789ab".into(), String::new(), String::new(), "effaced".into()));
    }
    /// Nobody is asked about these.
    #[test]
    fn where_nothing_moves() {
        let t = tempfile::tempdir().unwrap();
        let (o, stop) = (Options { aur: "https://127.0.0.1:9".into(), ..Options::new(t.path().into()) }, AtomicBool::new(false));
        let room = Room::new(&o.cache).unwrap();
        let ask = Ask::new(&o, &room, &stop).unwrap();
        let of = |s: &str| state(&crate::pacman::tests::l("a-git", "1.r5.gab12cd3-1", &[], &[], &[]), &crate::info::tests::info("a-git", &format!("\tsource = {s}")), &ask, Instant::now() + SHORT);
        assert_eq!((of("https://a.org/a.tar.gz"), of("git+https://a.org/a#tag=v1"), of("git+http://a.org/a")), (Some(State::Same), Some(State::Same), None));
    }
    #[test]
    fn what_has_become_of_it() {
        assert_eq!((commit("r5.gab12cd3-1"), commit("20240101-1")), (Some("ab12cd3"), None));
        let new = |c: &str| Some(State::New(c.into()));
        let of = |v: &[&str]| by_commit(v.iter().map(|c| (!c.is_empty()).then(|| (*c).to_owned())), &["2b7e859c4", "ab12cd3"]);
        assert_eq!((of(&["aaaaaaaaaa", "2b7e859c4fff", "cccccccccc"]), of(&["aaaaaaaaaa", "bbbbbbbbbb"]), of(&["", "ab12cd3fff"]), of(&["aaaaaaaaaa", ""]), of(&[""]), of(&[])), (Some(State::Same), new("aaaaaaaaaa"), Some(State::Same), None, None, None));
        let of = |v: &[i64]| by_time(v.iter().map(|t| (*t > 0).then(|| (format!("c{t}"), *t))), 5);
        assert_eq!((of(&[1, 5]), of(&[1, 6]), of(&[0, 6]), of(&[1, 0]), of(&[0])), (Some(State::Same), new("c6"), new("c6"), None, None));
        let of = |v: &[&str]| by_from(v.iter().map(|c| (!c.is_empty()).then(|| (*c).to_owned())), &["a".into(), "b".into()]);
        assert_eq!((of(&["a", "b"]), of(&["a", "c"]), of(&["", "c"]), of(&["a", ""])), (Some(State::Same), new("c"), new("c"), None));
    }
}
