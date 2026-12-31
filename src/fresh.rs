//! What of the AUR's there's a newer version of. Of what's made from the last state of a project it's asked which one that is, without fetching any of it.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use crate::door::{self, Door};
use crate::info::Info;
use crate::json::Json;
use crate::pacman::{self, Local, noted};
use crate::plan::{Plan, make};
use crate::process::{Room, run, said};
use crate::notes::{Note, is_newer};
use crate::recipe::{Ask, Found, git, is_commit};
use crate::vaur::Verdict;
use crate::web::{self, Miss, escape};
use crate::{Fail, Options, each};

/// How a package is called that's made from a project's last state, and how short a commit may be in a version.
pub const GIT: &str = "-git";
const COMMIT: usize = 7;
/// Of so many projects it's looked whether they have changed, if the version doesn't say from which commits something is.
pub const PROJECTS: usize = 3;
/// How long one project may take, and what its server may say, in bytes.
const SHORT: Duration = Duration::from_secs(30);
const SAID: usize = 1 << 20;

/// An installed package there's something newer of.
#[derive(Clone, PartialEq, Debug)]
pub struct Update { pub name: String, pub old: String, /** What its recipe says. */ pub new: String, /** The project it's made from has changed, and the version only shows once it's built. */ pub moving: bool, pub verdict: Verdict, /** The user holds it back in pacman's settings. */ pub ignored: bool }
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Updates { pub list: Vec<Update>, /** Neither a repository nor the AUR has these. */ pub missing: Vec<String>, /** Nobody could say of these whether there's a newer one. */ pub unchecked: Vec<String>, /** VAUR was to be asked. */ pub vaur: bool }

/// What has become of the project an installed package is made from.
#[derive(Clone, PartialEq, Debug)]
pub enum State { /** It's still at what the package was made from. */ Same, /** It has changed since, and is at this commit now. */ New(String), /** That couldn't be found out, or it's none of those that are asked about. */ Unknown }
/// Asks for each of these installed packages from the AUR what has become of its project. Only for those whose names end in `-git`: the version of the others says all there is to know.
pub fn states(names: &[String], o: &Options, stop: &AtomicBool) -> Result<Vec<State>, Fail> {
    let room = Room::new(&o.cache)?;
    let (all, o) = (pacman::locals(), Options { vaur: false, ..o.clone() });
    let ask = Ask::new(&o, &room, stop)?;
    let found = ask.look(&names.iter().filter(|n| n.ends_with(GIT)).map(|n| (n.clone(), n.clone())).collect::<Vec<_>>())?;
    let v: Vec<(&Local, Found)> = names.iter().filter_map(|n| Some((all.iter().find(|l| l.name == *n)?, found.get(n)?.clone()))).collect();
    let s = moved(&v, &ask);
    if stop.load(Relaxed) { return Err(Fail::Stopped); }
    Ok(names.iter().map(|n| v.iter().position(|v| v.0.name == *n).map_or(State::Unknown, |i| s[i].clone())).collect())
}

/// Looks at all that's installed and in none of pacman's repositories.
pub fn updates(o: &Options, stop: &AtomicBool) -> Result<Updates, Fail> {
    let room = Room::new(&o.cache)?;
    let (all, foreign, held) = (pacman::locals(), pacman::foreign(), pacman::setting("IgnorePkg"));
    // Debugging symbols come with what they're for.
    let own: Vec<&Local> = all.iter().filter(|l| foreign.contains(&l.name) && !(l.name.ends_with("-debug") && all.iter().any(|a| l.name.strip_suffix("-debug") == Some(&a.name)))).collect();
    let ask = Ask::new(o, &room, stop)?;
    // VAUR may know some of them while the AUR can't be reached.
    let (found, miss) = ask.seek(&own.iter().map(|l| (l.name.clone(), l.name.clone())).collect::<Vec<_>>());
    if found.is_empty() && let Some(f) = miss { return Err(f); }
    let mut u = Updates { vaur: o.vaur, ..Default::default() };
    let mut same = vec![];
    let put = |u: &mut Updates, l: &Local, f: &Found, moving| u.list.push(Update { name: l.name.clone(), old: l.version.clone(), new: f.version.clone(), moving, verdict: f.verdict.clone(), ignored: pacman::is_ignored(&held, &l.name) });
    for l in own { match found.get(&l.name) { Some(f) if is_newer(&f.version, l, o) => put(&mut u, l, f, l.name.ends_with(GIT)), Some(f) => same.push((l, f.clone())), None if miss.is_some() => u.unchecked.push(l.name.clone()), None => u.missing.push(l.name.clone()) } }
    for ((l, f), s) in same.iter().zip(moved(&same, &ask)) { match s { State::New(_) => put(&mut u, l, f, true), State::Unknown => u.unchecked.push(l.name.clone()), State::Same => {} } }
    if stop.load(Relaxed) { return Err(Fail::Stopped); }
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
        }).collect::<Vec<_>>().into()), ("missing", self.missing.iter().map(Json::from).collect::<Vec<_>>().into()), ("unchecked", self.unchecked.iter().map(Json::from).collect::<Vec<_>>().into())].into()
    }
}

/// What has become of the project each is made from. The version of those that aren't made from one says all there is to know.
pub fn moved(v: &[(&Local, Found)], ask: &Ask) -> Vec<State> {
    let at: Vec<usize> = { let k = ask.known(); (0..v.len()).filter(|n| v[*n].0.name.ends_with(GIT) && !k.moved.contains_key(&v[*n].0.name)).collect() };
    let infos = web::get(&at.iter().map(|n| format!("{}/cgit/aur.git/plain/.SRCINFO?h={}", ask.o.aur, escape(&v[*n].1.base))).collect::<Vec<_>>(), ask.room, ask.stop);
    // Not every AUR has such pages, but all of them have the recipes. One that only has too much to do isn't asked for more.
    let mut from: Vec<Option<Info>> = infos.iter().map(|b| Info::read(&String::from_utf8_lossy(b.as_ref().ok()?))).collect();
    let rest: Vec<usize> = (0..at.len()).filter(|n| from[*n].is_none() && matches!(infos[*n], Ok(_) | Err(Miss::Gone))).collect();
    for (n, r) in rest.iter().zip(ask.fetch(&rest.iter().map(|n| v[at[*n]].1.clone()).collect::<Vec<_>>())) { from[*n] = r.ok().map(|r| r.info.clone()); }
    let all: Vec<(&Local, Option<Info>)> = at.iter().zip(from).map(|(n, i)| (v[*n].0, i)).collect();
    let new = each(&all, &|(l, i)| i.as_ref().and_then(|i| state(l, i, ask)).unwrap_or(State::Unknown));
    let mut k = ask.known();
    for (n, new) in at.into_iter().zip(new) { k.moved.insert(v[n].0.name.clone(), new); }
    v.iter().map(|(l, _)| k.moved.get(&l.name).cloned().unwrap_or(State::Same)).collect()
}
fn state(l: &Local, i: &Info, ask: &Ask) -> Option<State> {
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
        if let Some(n) = last_time.as_ref().filter(|n| n.tells(l, built) && n.from.len() == v.len()) { return by_from(v.iter().map(|(u, at)| head(u, at, ask)), &n.from); }
        return by_time(v.iter().map(|(u, at)| last(u, at, ask)), built.max(last_time.filter(|n| n.is_behind(l, built)).map_or(0, |n| n.time)));
    }
    // One of them is the one that's in the version, mostly the first. There may be more than a hundred.
    by_commit(v.iter().take(12).map(|(u, at)| head(u, at, ask)), &known)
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
    let mut c = git(room.path(), &[&FAR[..], args].concat());
    if !shut { return Some((c, None)); }
    c.envs(door::told());
    let d = Door::new(&mut c).ok()?;
    Some((c, Some(d)))
}
/// Which commit that is now.
fn head(url: &str, at: &str, ask: &Ask) -> Option<String> {
    let (mut c, _door) = far(ask.room, &["ls-remote", "-q", "--", url, at], ask.o.sandbox)?;
    let s = String::from_utf8_lossy(&said(&mut c, ask.stop, SHORT, SAID)?).into_owned();
    s.lines().filter_map(|l| l.split_once('\t')).find(|l| l.1 == at).map(|l| l.0.to_owned()).filter(|c| is_commit(c))
}
/// Which one that is, and when it was made, in seconds.
fn last(url: &str, at: &str, ask: &Ask) -> Option<(String, i64)> {
    let room = Room::new(&ask.o.cache).ok()?;
    run(&mut git(room.path(), &["init", "-q", "--bare", "--template=", "."]), ask.stop, Some(SHORT), false, &mut |_| {}).ok().filter(|ok| *ok)?;
    let (mut c, _door) = far(&room, &["fetch", "-q", "--depth=1", "--filter=tree:0", "--no-tags", "--no-write-fetch-head", "--no-auto-maintenance", "--", url, &format!("{at}:refs/heads/simaur")], ask.o.sandbox)?;
    run(&mut c, ask.stop, Some(SHORT), false, &mut |_| {}).ok().filter(|ok| *ok)?;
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
        let of = |s: &str| state(&crate::pacman::tests::l("a-git", "1.r5.gab12cd3-1", &[], &[], &[]), &crate::info::tests::info("a-git", &format!("\tsource = {s}")), &ask);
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
