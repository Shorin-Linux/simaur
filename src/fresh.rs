//! What of the AUR's there's a newer version of. Of what's made from the last state of a project it's asked which one that is, without fetching any of it.

use std::sync::atomic::AtomicBool;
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
const GIT: &str = "-git";
const COMMIT: usize = 7;
/// How long one project may take, and what its server may say, in bytes.
const SHORT: Duration = Duration::from_secs(30);
const SAID: usize = 1 << 20;

/// An installed package there's something newer of.
#[derive(Clone, PartialEq, Debug)]
pub struct Update { pub name: String, pub old: String, /** What its recipe says. */ pub new: String, /** The project it's made from has changed, and the version only shows once it's built. */ pub moving: bool, pub verdict: Verdict, /** The user holds it back in pacman's settings. */ pub ignored: bool }
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Updates { pub list: Vec<Update>, /** Neither a repository nor the AUR has these. */ pub missing: Vec<String>, /** VAUR was to be asked. */ pub vaur: bool }

/// Looks at all that's installed and in none of pacman's repositories.
pub fn updates(o: &Options, stop: &AtomicBool) -> Result<Updates, Fail> {
    let room = Room::new(&o.cache)?;
    let (all, foreign, held) = (pacman::locals(), pacman::foreign(), pacman::setting("IgnorePkg"));
    // Debugging symbols come with what they're for.
    let own: Vec<&Local> = all.iter().filter(|l| foreign.contains(&l.name) && !(l.name.ends_with("-debug") && all.iter().any(|a| l.name.strip_suffix("-debug") == Some(&a.name)))).collect();
    let ask = Ask::new(o, &room, stop)?;
    let found = ask.look(&own.iter().map(|l| (l.name.clone(), l.name.clone())).collect::<Vec<_>>())?;
    let mut u = Updates { vaur: o.vaur, ..Default::default() };
    let mut same = vec![];
    let put = |u: &mut Updates, l: &Local, f: &Found, moving| u.list.push(Update { name: l.name.clone(), old: l.version.clone(), new: f.version.clone(), moving, verdict: f.verdict.clone(), ignored: pacman::is_ignored(&held, &l.name) });
    for l in own { match found.get(&l.name) { Some(f) if is_newer(&f.version, l, o) => put(&mut u, l, f, l.name.ends_with(GIT)), Some(f) => same.push((l, f.clone())), None => u.missing.push(l.name.clone()) } }
    for ((l, f), new) in same.iter().zip(moved(&same, &ask)) { if new { put(&mut u, l, f, true); } }
    u.list.sort_by(|a, b| a.name.cmp(&b.name));
    u.missing.sort();
    Ok(u)
}
impl Updates {
    /// Works out all it takes to update these of them. Those that can't be are left out.
    pub fn plan(&self, names: &[String], o: &Options, stop: &AtomicBool) -> Result<Plan, Fail> { make(names, true, o, stop) }
    pub fn json(&self) -> Json {
        [("format", 1u64.into()), ("vaur", self.vaur.into()), ("updates", self.list.iter().map(|u| {
            let (verdict, danger, why) = match &u.verdict { Verdict::Safe => ("safe", 0, ""), Verdict::Unsafe { danger, why } => ("unsafe", *danger, why.as_str()), Verdict::New => ("new", 0, ""), Verdict::Unknown => ("unknown", 0, "") };
            [("name", (&u.name).into()), ("old", (&u.old).into()), ("new", (&u.new).into()), ("moving", u.moving.into()), ("ignored", u.ignored.into()), ("verdict", verdict.into()), ("danger", u64::from(danger).into()), ("reason", why.into())].into()
        }).collect::<Vec<_>>().into()), ("missing", self.missing.iter().map(Json::from).collect::<Vec<_>>().into())].into()
    }
}

/// Whether the project each is made from has changed since. What can't be asked for is taken for the same.
pub fn moved(v: &[(&Local, Found)], ask: &Ask) -> Vec<bool> {
    let at: Vec<usize> = { let k = ask.known(); (0..v.len()).filter(|n| v[*n].0.name.ends_with(GIT) && !k.moved.contains_key(&v[*n].0.name)).collect() };
    let infos = web::get(&at.iter().map(|n| format!("{}/cgit/aur.git/plain/.SRCINFO?h={}", ask.o.aur, escape(&v[*n].1.base))).collect::<Vec<_>>(), ask.room, ask.stop);
    let mut infos: Vec<Option<Info>> = infos.into_iter().map(|b| match b { Ok(b) => Info::read(&String::from_utf8_lossy(&b)), Err(Miss::Gone) => None, Err(_) => Some(Info::default()) }).collect();
    // Not every AUR has such pages, but all of them have the recipes. One that only has too much to do isn't asked for more.
    let rest: Vec<usize> = (0..at.len()).filter(|n| infos[*n].is_none()).collect();
    for (n, r) in rest.iter().zip(ask.fetch(&rest.iter().map(|n| v[at[*n]].1.clone()).collect::<Vec<_>>())) { infos[*n] = r.ok().map(|r| r.info); }
    let all: Vec<(&Local, Vec<(String, String)>)> = at.iter().zip(infos).map(|(n, i)| (v[*n].0, i.map_or(vec![], |i| i.moving()))).collect();
    let new = each(&all, &|(l, v)| is_new(l, v, ask).unwrap_or(false));
    let mut k = ask.known();
    for (n, new) in at.into_iter().zip(new) { k.moved.insert(v[n].0.name.clone(), new); }
    v.iter().map(|(l, _)| k.moved.get(&l.name) == Some(&true)).collect()
}
fn is_new(l: &Local, v: &[(String, String)], ask: &Ask) -> Option<bool> {
    // It may have been built since, and wasn't newer.
    let last_time = Note::of(l, ask.o);
    let known: Vec<&str> = std::iter::once(&l.version).chain(last_time.as_ref().map(|n| &n.made)).flat_map(|v| commits(v)).collect();
    // It has several of them, or none is in the version it had last: then it's by when the last change was made.
    if commits(last_time.as_ref().map_or(&l.version, |n| &n.made)).next().is_none() {
        let built: i64 = noted(&l.name, &l.version, "BUILDDATE")?.parse::<i64>().ok()?.max(last_time.map_or(0, |n| n.time));
        return Some(v.iter().take(3).any(|(u, at)| last(u, at, ask).is_some_and(|t| t > built)));
    }
    // One of them is the one that's in the version, mostly the first. There may be more than a hundred.
    let mut asked = false;
    for (u, at) in v.iter().take(12) { let Some(c) = head(u, at, ask) else { continue }; asked = true; if known.iter().any(|o| c.starts_with(o)) { return Some(false); } }
    asked.then_some(true)
}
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
/// When it was made, in seconds.
fn last(url: &str, at: &str, ask: &Ask) -> Option<i64> {
    let room = Room::new(&ask.o.cache).ok()?;
    run(&mut git(room.path(), &["init", "-q", "--bare", "--template=", "."]), ask.stop, Some(SHORT), false, &mut |_| {}).ok().filter(|ok| *ok)?;
    let (mut c, _door) = far(&room, &["fetch", "-q", "--depth=1", "--filter=tree:0", "--no-tags", "--no-write-fetch-head", "--no-auto-maintenance", "--", url, &format!("{at}:refs/heads/simaur")], ask.o.sandbox)?;
    run(&mut c, ask.stop, Some(SHORT), false, &mut |_| {}).ok().filter(|ok| *ok)?;
    String::from_utf8_lossy(&said(&mut git(room.path(), &["log", "-1", "--no-show-signature", "--format=%ct", "refs/heads/simaur"]), ask.stop, SHORT, 100)?).trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_commit_in_a_version() {
        let of = |v: &str| commits(v).collect::<Vec<_>>().join(" ");
        assert_eq!((of("1.2.r5.gabcdef0-1"), of("r1520.ab12cd3-1"), of("2:0.1.0.r3.g0123456789ab-2"), of("20240101-1"), of("1.2.3-1"), of("r12.effaced-1")), ("abcdef0".into(), "ab12cd3".into(), "0123456789ab".into(), String::new(), String::new(), "effaced".into()));
    }
}
