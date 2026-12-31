//! What's to be installed, from where, in which order and why.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::build::{Built, unsaid};
use crate::check::{Item, is_name, is_sum};
use crate::fresh::{self, State};
use crate::json::Json;
use crate::notes::is_newer;
use crate::pacman::{self, Local, clean, is_against, is_need, noted};
use crate::process::{Room, at, command};
use crate::recipe::{self, Ask, Found, Recipe, is_behind, is_commit};
use crate::root::{self, Action, Reason};
use crate::vaur::Verdict;
use crate::versions::{fits, wish};
use crate::{Fail, Options};

/// As many recipes may belong to one plan.
pub const MANY: usize = 200;
/// The form `Plan::json` has. What's added to it later doesn't change this.
const FORMAT: u64 = 1;
const LIST: &str = "plan.json";
/// More than that has nobody.
const LONG: u64 = 16 << 20;

/// Why a package is to be there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum For { /** It was asked for. */ Asked, /** Something that was asked for needs it to run. */ Needed, /** Something is built with it, and it goes again afterwards. */ Build }
impl For {
    pub fn name(self) -> &'static str { match self { For::Asked => "asked", For::Needed => "needed", For::Build => "build" } }
    fn read(j: &Json) -> Option<For> { [For::Asked, For::Needed, For::Build].into_iter().find(|f| j.text("for") == Some(f.name())) }
}
/// One from a repository of pacman's, and how much of it has to be downloaded.
#[derive(Clone, PartialEq, Debug)]
pub struct Package { pub item: Item, pub size: u64, pub why: For }
/// A recipe, and which of its packages are wanted.
#[derive(Clone, PartialEq, Debug)]
pub struct Part { pub recipe: Arc<Recipe>, pub packages: Vec<(String, For)> }
impl Part { pub(crate) fn names(&self) -> Vec<&str> { self.packages.iter().map(|p| p.0.as_str()).collect() } }
/// An installed one that goes, as it can't be there together with a new one.
#[derive(Clone, PartialEq, Debug)]
pub struct Gone { pub name: String, pub version: String, pub by: String, /** `by` stays in its place, and either a repository says that it does, with which pacman doesn't ask either when it updates the system, or it's from the same recipe, which doesn't make the old one any more. */ pub automatic: bool }

/// Something that's needed and that several provide. The first of them was taken, and [`Options::prefer`] takes another one.
#[derive(Clone, PartialEq, Debug)]
pub struct Choice { pub need: String, /** Nothing if it was asked for. */ pub by: String, pub from: Vec<Offer> }
#[derive(Clone, PartialEq, Debug)]
pub struct Offer { /** `aur` for the AUR. */ pub repo: String, pub name: String, pub version: String, /** None in a repository. */ pub votes: u64 }

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Plan {
    /** All that was asked for. */ pub names: Vec<String>,
    /** Those of them there's nothing to install for. */ pub current: Vec<Item>, /** Of these, those that are only there for others so far. They're marked as the user's own. With `asdeps` it's those that would go once nobody builds with them any more, and that stay now. */ pub mark: Vec<Item>,
    pub repository: Vec<Package>, /** Each before those that need it. */ pub aur: Vec<Part>, pub remove: Vec<Gone>,
    /** VAUR was to be asked. Otherwise there's no verdict about any of it. */ pub vaur: bool,
    /** It's built in a sandbox. Then nothing from the AUR that's only for building is installed. */ pub sandbox: bool,
    /** Those that were asked for as well and can't be installed, each with the reason. They're in none of the lists above. */ pub left: Vec<(String, Fail)>,
    /** Those of the installed ones of which nobody could say whether there's a newer one. */ pub unchecked: Vec<String>,
    /** Where something else could have been taken. Of the repositories' packages only with [`Options::choices`] or [`Options::prefer`]. */ pub choices: Vec<Choice>,
    /** What was asked for is only there for others if it's new, and stays what it was if it isn't. Otherwise it's marked as the user's own. */ pub asdeps: bool,
    /** Those from the AUR that were asked for are built and installed even if they're there already, whatever version they have. */ pub rebuild: bool,
}

fn serves(parts: &[Part], dep: &str) -> bool { parts.iter().any(|p| p.packages.iter().any(|n| p.recipe.info.serves(&n.0, dep))) }
/// What these need to be built and to run that isn't there and that none of them is, each with who needs it.
fn needs(parts: &[Part], l: &[Local]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = vec![];
    for p in parts { for d in p.recipe.info.needs(&p.names()) { if !v.iter().any(|o| o.0 == d) && !l.iter().any(|l| l.serves(&d)) && !serves(parts, &d) { v.push((d, p.recipe.base.clone())); } } }
    if let Some(p) = parts.first() { for d in unsaid(parts.iter().map(|p| &*p.recipe)) { if !v.iter().any(|o| o.0 == *d) && !l.iter().any(|l| l.serves(d)) { v.push(((*d).into(), p.recipe.base.clone())); } } }
    v
}
/// The same for one of them, each by its own words.
fn lacking(p: &Part, parts: &[Part], l: &[Local]) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for d in p.recipe.info.needs(&p.names()).into_iter().chain(unsaid(std::iter::once(&*p.recipe)).iter().map(|d| (*d).to_owned())) { if !v.contains(&d) && !l.iter().any(|l| l.serves(&d)) && !serves(parts, &d) { v.push(d); } }
    v
}
fn take(parts: &mut Vec<Part>, r: Option<Arc<Recipe>>, base: &str, name: &str) -> bool {
    match (parts.iter_mut().find(|p| p.recipe.base == base), r) {
        (Some(p), _) => { let new = !p.packages.iter().any(|n| n.0 == name); if new { p.packages.push((name.into(), For::Build)); } new }
        (None, Some(recipe)) => { parts.push(Part { recipe, packages: vec![(name.into(), For::Build)] }); true }
        _ => false,
    }
}
/// Which of the others have something of that.
fn others(v: &[Part], i: usize, needs: &[String]) -> Vec<usize> { (0..v.len()).filter(|n| *n != i && needs.iter().any(|d| serves(&v[*n..=*n], d))).collect() }
/// Each after those it needs. Of those that need each other to run, one is built without the others, and they're installed together.
fn in_order(mut v: Vec<Part>) -> Result<Vec<Part>, Fail> {
    let (mut out, mut round) = (vec![], vec![]);
    while !v.is_empty() {
        let needs: Vec<Vec<usize>> = (0..v.len()).map(|i| others(&v, i, &v[i].recipe.info.needs(&v[i].names()))).collect();
        let all = |i: usize| { let (mut to, mut n) = (needs[i].clone(), 0); while n < to.len() { for m in &needs[to[n]] { if !to.contains(m) { to.push(*m); } } n += 1; } to };
        let is_free = |i: &usize| needs[*i].is_empty();
        // Whoever needs one of a round needs all of it.
        let next = (0..v.len()).filter(|i| round.contains(&v[*i].recipe.base)).find(is_free).or_else(|| (0..v.len()).find(is_free));
        let Some(i) = next.or_else(|| {
            let i = (0..v.len()).find(|i| all(*i).contains(i) && others(&v, *i, &v[*i].recipe.info.tools()).is_empty())?;
            round.extend(all(i).into_iter().filter(|n| all(*n).contains(&i)).map(|n| v[n].recipe.base.clone()));
            Some(i)
        }) else { return Err(Fail::Cycle((0..v.len()).filter(|i| all(*i).contains(i)).map(|i| v[i].recipe.base.clone()).collect())) };
        out.push(v.remove(i));
    }
    Ok(out)
}
/// Which of the new ones can be installed now: not those that need one of the later ones, or that would take from an installed one what it needs as long as there's no newer one of that.
fn together(new: &[&Local], later: &[Local], l: &[Local]) -> Vec<bool> {
    let mut keep = vec![true; new.len()];
    loop {
        let now = || new.iter().zip(&keep).filter(|k| *k.1).map(|k| *k.0);
        let stays: Vec<&Local> = l.iter().filter(|l| !now().any(|n| n.name == l.name)).collect();
        let is_there = |d: &str| now().any(|n| n.serves(d)) || stays.iter().any(|s| s.serves(d));
        let comes = |d: &str| later.iter().any(|w| w.serves(d)) || new.iter().zip(&keep).any(|(n, k)| !k && n.serves(d));
        // Those that wait for a newer one of themselves, and what they'd miss.
        let miss: Vec<&String> = stays.iter().filter(|s| later.iter().any(|w| w.name == s.name) || new.iter().any(|n| n.name == s.name)).flat_map(|s| &s.depends).filter(|d| !is_there(d)).collect();
        let waits = |n: &Local| n.depends.iter().any(|d| !is_there(d) && comes(d)) || l.iter().any(|o| o.name == n.name && miss.iter().any(|d| o.serves(d)));
        let Some(i) = (0..new.len()).find(|i| keep[*i] && waits(new[*i])) else { return keep };
        keep[i] = false;
    }
}
/// Marks what stays: what was asked for, and what that needs to run.
fn mark(v: &mut [Part], own: &[String], l: &[Local]) {
    for p in v.iter_mut() { for n in &mut p.packages { n.1 = if own.contains(&n.0) { For::Asked } else { For::Build }; } }
    loop {
        let run = running(v, l);
        let mut more = false;
        for p in v.iter_mut() { for n in &mut p.packages { if n.1 == For::Build && run.iter().any(|d| p.recipe.info.serves(&n.0, d)) { n.1 = For::Needed; more = true; } } }
        if !more { return; }
    }
}
/// What those that stay need to run and isn't there.
fn running(v: &[Part], l: &[Local]) -> Vec<String> { v.iter().flat_map(|p| p.packages.iter().filter(|n| n.1 != For::Build).flat_map(|n| p.recipe.info.of(&n.0, "depends"))).filter(|d| !l.iter().any(|l| l.serves(d))).collect() }

/// Which of those that were asked for are made by one of these recipes, or need something that is.
fn lead(parts: &[Part], asked: &[String], to: &[&str]) -> Vec<String> {
    asked.iter().filter(|n| {
        let mut v: Vec<usize> = (0..parts.len()).filter(|i| parts[*i].packages.iter().any(|p| p.0 == **n)).collect();
        let mut i = 0;
        while i < v.len() { for m in others(parts, v[i], &parts[v[i]].recipe.info.needs(&parts[v[i]].names())) { if !v.contains(&m) { v.push(m); } } i += 1; }
        v.iter().any(|i| to.contains(&parts[*i].recipe.base.as_str()))
    }).cloned().collect()
}
/// Why it can't be done, and because of which of those that were asked for, if that can be told.
struct No { why: Fail, of: Vec<String> }
impl No {
    /// As long as pacman has no list of a repository, what's in there is only missing to us.
    fn known(self) -> No { if matches!(self.why, Fail::Missing(_) | Fail::Needs { .. }) && !pacman::has_lists() { Fail::Outdated(vec![]).into() } else { self } }
}
impl From<Fail> for No { fn from(why: Fail) -> Self { No { why, of: vec![] } } }
impl From<std::io::Error> for No { fn from(e: std::io::Error) -> Self { Fail::from(e).into() } }

/// How a name begins that only the AUR counts for, whatever a repository has under it.
const IN_AUR: &str = "aur/";
/// What's wanted, and what of that only from the AUR. `renew` if all of these are known to be newer than what's installed.
struct Wish<'a> { names: &'a [String], far: &'a [String], renew: bool, asdeps: bool, partial: bool }
pub fn make(names: &[String], renew: bool, o: &Options, stop: &AtomicBool) -> Result<Plan, Fail> {
    let room = Room::new(&o.cache)?;
    let far: Vec<String> = names.iter().filter_map(|n| n.strip_prefix(IN_AUR)).map(str::to_owned).collect();
    let names: Vec<String> = names.iter().map(|n| n.strip_prefix(IN_AUR).unwrap_or(n).to_owned()).collect();
    planned(Wish { names: &names, far: &far, renew, asdeps: o.asdeps || renew, partial: o.partial || renew }, &Ask::new(o, &room, stop)?)
}
fn planned(w: Wish, ask: &Ask) -> Result<Plan, Fail> {
    let (mut names, mut left): (Vec<String>, Vec<(String, Fail)>) = (vec![], vec![]);
    for n in w.names { if !names.contains(n) { names.push(n.clone()); } }
    loop {
        let No { why, of } = match worked_out(&names, &w, ask) { Ok(p) => return Ok(Plan { left, ..p }), Err(no) => no.known() };
        if !w.partial || matches!(why, Fail::Stopped | Fail::Space | Fail::Many) { return Err(why); }
        let (go, stay): (Vec<_>, Vec<_>) = names.iter().cloned().partition(|n| of.contains(n));
        if go.is_empty() {
            // Nobody can say because of which it is.
            if !is_about_some(&why) || names.is_empty() { return Err(why); }
            let (mut kept, mut best) = (vec![], Plan::default());
            for v in names.chunks(names.len().div_ceil(2)) { fill(&mut kept, v, &mut best, &mut left, &mut |v| worked_out(v, &w, ask).map_err(No::known))?; }
            return Ok(if kept.is_empty() { Plan { left, ..worked_out(&[], &w, ask).map_err(|n| n.why)? } } else { Plan { left, ..best } });
        }
        names = stay;
        left.extend(go.into_iter().map(|n| { let why = if let Fail::Missing(_) = why { Fail::Missing(vec![n.clone()]) } else { why.clone() }; (n, why) }));
    }
}
/// Whether it may be fine without some of them. The rest is wrong with all of them.
fn is_about_some(f: &Fail) -> bool { match f { Fail::Missing(_) | Fail::Needs { .. } | Fail::Cycle(_) | Fail::Arch(_) | Fail::Conflict(..) | Fail::Breaks { .. } | Fail::Removes { .. } | Fail::Recipe(_) => true, Fail::Outdated(v) => !v.is_empty(), _ => false } }
/// Adds as many of `v` as go together with those before them, looking at half of them at a time.
fn fill<P>(kept: &mut Vec<String>, v: &[String], best: &mut P, left: &mut Vec<(String, Fail)>, f: &mut dyn FnMut(&[String]) -> Result<P, No>) -> Result<(), Fail> {
    let all = [&kept[..], v].concat();
    match f(&all) {
        Ok(p) => { (*kept, *best) = (all, p); Ok(()) }
        Err(No { why, .. }) if !is_about_some(&why) => Err(why),
        Err(No { why, .. }) if v.len() == 1 => { left.push((v[0].clone(), why)); Ok(()) }
        Err(_) => v.chunks(v.len().div_ceil(2)).try_for_each(|v| fill(kept, v, best, left, f)),
    }
}
fn worked_out(own: &[String], w: &Wish, ask: &Ask) -> Result<Plan, No> {
    let l = pacman::locals();
    let mut p = Plan { names: own.to_vec(), vaur: ask.o.vaur, sandbox: ask.o.sandbox, asdeps: w.asdeps, rebuild: ask.o.rebuild, ..Default::default() };
    let (mut far, mut asked, mut targets, mut missing): (Vec<Found>, Vec<String>, Vec<String>, Vec<String>) = (vec![], vec![], vec![], own.iter().filter(|n| !is_name(n)).cloned().collect());
    let some = pacman::serve(&own.iter().filter(|n| is_name(n) && !w.far.contains(n)).cloned().collect::<Vec<_>>())?.some;
    let there = pacman::there(&some)?;
    let mut rest: Vec<String> = own.iter().filter(|n| is_name(n) && !there.contains(n)).cloned().collect();
    let groups = pacman::groups(&rest.iter().filter(|n| some.contains(n)).cloned().collect::<Vec<_>>());
    rest.retain(|n| !groups.iter().any(|g| g.0 == *n));
    let have = |n: &str| l.iter().find(|l| l.name == n);
    let as_it_is = |l: &Local| Item { repo: "local".into(), name: l.name.clone(), version: l.version.clone() };
    for n in there.into_iter().chain(groups.iter().map(|g| g.1.clone())) { match have(&n) { Some(l) => p.current.push(as_it_is(l)), None => targets.push(n) } }
    // What's installed is good enough if nobody can say whether there's a newer one, but not to be built anew.
    let (mut found, miss) = ask.seek(&rest.iter().map(|n| (n.clone(), n.clone())).collect::<Vec<_>>());
    if let Some(f) = &miss && (w.renew || *f == Fail::Stopped) { return Err(f.clone().into()); }
    let lost: Vec<String> = rest.iter().filter(|n| p.rebuild && miss.is_some() && have(n).is_some() && !found.contains_key(*n)).cloned().collect();
    if let Some(why) = &miss && !lost.is_empty() { return Err(No { why: why.clone(), of: lost }); }
    let mut old = vec![];
    for n in rest {
        match (found.remove(&n), have(&n)) {
            (Some(f), Some(l)) if !w.renew && !p.rebuild && !is_newer(&f.version, l, ask.o) => old.push((l, f)),
            (Some(f), _) => far.push(f),
            // It has to be from the AUR, which doesn't have it.
            (None, Some(_)) if w.far.contains(&n) && miss.is_none() => missing.push(n),
            (None, Some(l)) => { p.current.push(as_it_is(l)); if miss.is_some() { p.unchecked.push(n); } }
            (None, None) => asked.push(n),
        }
    }
    let mut changed: Vec<String> = if w.renew { own.iter().filter(|n| n.ends_with(fresh::GIT)).cloned().collect() } else { vec![] };
    for ((l, f), s) in old.iter().zip(fresh::moved(&old, ask)) {
        if let State::New(_) = s { changed.push(f.name.clone()); far.push(f.clone()); continue; }
        p.current.push(as_it_is(l));
        if s == State::Unknown { p.unchecked.push(l.name.clone()); }
    }
    // Something in a repository may stand for it, as with pacman, if nothing that's there does.
    asked.retain(|n| { let l = l.iter().find(|l| !w.far.contains(n) && l.serves(n)); p.current.extend(l.map(as_it_is)); if l.is_some() && miss.is_some() { p.unchecked.push(n.clone()); } l.is_none() });
    // The AUR may have one of just that name, and as long as that can't be told nothing else is taken for it.
    if let Some(why) = miss && !asked.is_empty() { return Err(No { why, of: asked }); }
    let (others, none): (Vec<_>, Vec<_>) = asked.into_iter().partition(|n| some.contains(n));
    missing.extend(none);
    if !missing.is_empty() { return Err(No { why: Fail::Missing(missing.iter().map(|n| clean(n)).collect()), of: missing }); }
    fetch(&mut p.aur, &far, ask).map_err(|(why, n)| No { why, of: vec![n] })?;
    // The AUR may say that there's a newer one before it hands it out.
    if !p.rebuild {
        // Some are made from the last state of a project without a version that says so.
        let is_anew = |r: &Recipe, l: &Local| changed.contains(&l.name) && !r.info.moving().is_empty() && !is_behind(&r.info.version, &l.version);
        let is_same = |p: &Part, n: &str| have(n).filter(|l| !p.recipe.is_moving() && !is_newer(&p.recipe.info.version, l, ask.o) && !is_anew(&p.recipe, l));
        far.retain(|f| { let l = p.aur.iter().find(|p| p.recipe.base == f.base).and_then(|p| is_same(p, &f.name)); p.current.extend(l.map(as_it_is)); l.is_none() });
        for a in &mut p.aur { a.packages.retain(|n| far.iter().any(|f| f.name == n.0)); }
        p.aur.retain(|a| !a.packages.is_empty());
    }
    let asked: Vec<String> = far.iter().map(|f| f.name.clone()).collect();
    let is_own = |f: &pacman::Far| targets.contains(&f.item.name) || others.iter().any(|d| f.local.serves(d));

    let first = with(&targets, &others, &[])?;
    // What pacman would choose for these isn't sure yet, so whoever else needs some of that says so.
    let base: Vec<Local> = l.iter().cloned().chain(first.iter().filter(|f| targets.contains(&f.item.name)).map(|f| f.local.clone())).collect();
    // As with makepkg, a group is nothing that can be needed: installing it wouldn't change that it's missing.
    let (mut served, mut grouped): (Vec<String>, Vec<String>) = (vec![], vec![]);
    loop {
        if ask.stop.load(Relaxed) { return Err(Fail::Stopped.into()); }
        let lacks: Vec<(String, String)> = needs(&p.aur, &base).into_iter().filter(|d| !served.contains(&d.0)).collect();
        // Another package of a recipe that's here already.
        let beside: Vec<(String, String)> = lacks.iter().filter_map(|(d, _)| p.aur.iter().find_map(|p| Some((p.recipe.base.clone(), p.recipe.info.packages().find(|n| p.recipe.info.serves(n, d))?.to_owned())))).collect();
        if beside.iter().fold(false, |more, (b, n)| take(&mut p.aur, None, b, n) || more) { continue; }
        let by = |d: &str| lacks.iter().find(|l| l.0 == d).map_or_else(String::new, |l| l.1.clone());
        let lacking = |parts: &[Part], d: &str| No { of: lead(parts, &asked, &[&by(d)]), why: Fail::Needs { what: clean(d), by: by(d) } };
        // What can't be a package's name won't be found anywhere, and nobody is asked for it.
        if let Some((d, _)) = lacks.iter().find(|d| !is_need(&d.0)) { return Err(lacking(&p.aur, d)); }
        let (asked_for, mut rest): (Vec<String>, Vec<String>) = lacks.iter().map(|d| d.0.clone()).partition(|d| !grouped.contains(d));
        let pacman::Served { mut some, none, groups: known } = pacman::serve(&asked_for)?;
        rest.extend(none);
        let is_known = known.is_some();
        for d in known.into_iter().flatten() { some.retain(|s| *s != d); grouped.push(d.clone()); rest.push(d); }
        if rest.is_empty() { served.extend(some); break; }
        // Meanwhile it's looked which of the others are only groups. They're among the rest the next time.
        let (found, known) = std::thread::scope(|s| { let t = (!is_known).then(|| s.spawn(|| pacman::serve(&some))); (ask.find(&rest), t.map(|t| t.join().unwrap_or(Err(Fail::Stopped)))) });
        if let Some(v) = known.transpose()?.and_then(|k| k.groups) { some.retain(|s| !v.contains(s)); grouped.extend(v); }
        served.extend(some);
        let mut new = vec![];
        for (d, v) in rest.iter().zip(found?) {
            if v.len() > 1 { p.choices.push(Choice { need: d.clone(), by: by(d), from: v.iter().map(|f| Offer { repo: "aur".into(), name: f.name.clone(), version: f.version.clone(), votes: f.votes }).collect() }); }
            new.push(v.into_iter().next().ok_or_else(|| lacking(&p.aur, d))?);
        }
        match fetch(&mut p.aur, &new, ask) {
            Ok(true) => {}
            // What its .SRCINFO says isn't what the server says.
            Ok(false) => return Err(lacking(&p.aur, &rest[0])),
            Err((why, n)) => { let d = new.iter().position(|f| f.name == n).map_or("", |i| &rest[i]); return Err(No { of: lead(&p.aur, &asked, &[&by(d)]), why }); }
        }
    }
    let because = |why: Fail, to: &[&str]| No { of: lead(&p.aur, &asked, to), why };
    if let Some((b, n)) = p.aur.iter().flat_map(|p| p.packages.iter().filter(|n| !p.recipe.info.fits_here(&n.0)).map(|n| (&p.recipe.base, &n.0))).next() { return Err(because(Fail::Arch(n.clone()), &[b])); }
    let v = in_order(p.aur.clone()).map_err(|why| if let Fail::Cycle(v) = &why { because(why.clone(), &v.iter().map(String::as_str).collect::<Vec<_>>()) } else { why.into() })?;
    p.aur = v;
    mark(&mut p.aur, &asked, &base);

    let runs: Vec<String> = running(&p.aur, &base).into_iter().filter(|d| served.contains(d)).collect();
    let and = |v: &[String]| others.iter().chain(v).cloned().collect::<Vec<_>>();
    let mut picks: Vec<(String, String)> = vec![];
    let (mut offers, is_shown) = (None, ask.o.choices || !ask.o.prefer.is_empty());
    let (run, all) = loop {
        // Each of them takes pacman a while.
        let (run, all) = std::thread::scope(|s| {
            let all = (!served.iter().all(|d| runs.contains(d))).then(|| s.spawn(|| with(&targets, &and(&served), &picks)));
            let run = if runs.is_empty() && picks.is_empty() { Ok(first.clone()) } else { with(&targets, &and(&runs), &picks) };
            (run, all.map(|t| t.join().unwrap_or(Err(Fail::Stopped))))
        });
        let run = run?;
        let all = all.unwrap_or_else(|| Ok(run.clone()))?;
        let who = |d: &str| p.aur.iter().find(|p| p.recipe.info.needs(&p.names()).iter().any(|n| n == d)).map_or_else(String::new, |p| p.recipe.base.clone());
        let v: Vec<Choice> = choices(&all, others.iter().chain(&served).map(|d| (d.clone(), who(d))).collect(), &l, &mut || if is_shown { offers.get_or_insert_with(pacman::providers).clone() } else { vec![] }).into_iter().filter(|c| !targets.contains(&c.from[0].name)).collect();
        let new: Vec<(String, String)> = v.iter().filter_map(|c| Some((c.need.clone(), ask.o.prefer.iter().find(|n| c.from.iter().any(|o| o.name == **n))?.clone()))).filter(|n| !picks.contains(n)).collect();
        if new.iter().all(|n| v.iter().any(|c| c.from[0].name == n.1)) { p.choices.splice(0..0, v); break (run, all); }
        picks.extend(new);
    };
    p.repository = all.iter().map(|f| Package { item: f.item.clone(), size: f.size, why: if is_own(f) { For::Asked } else if run.iter().any(|r| r.item.name == f.item.name) { For::Needed } else { For::Build } }).collect();
    let half: Vec<String> = all.iter().filter(|f| have(&f.item.name).is_some_and(|l| l.version != f.item.version)).map(|f| f.item.name.clone()).collect();
    let instead: Vec<(String, Vec<String>)> = all.iter().filter(|f| !f.replaces.is_empty()).map(|f| (f.item.name.clone(), f.replaces.clone())).collect();
    let new: Vec<Local> = all.into_iter().map(|f| f.local).chain(p.aur.iter().flat_map(|p| p.packages.iter().filter(|n| !ask.o.sandbox || n.1 != For::Build).map(|n| p.recipe.info.as_local(&n.0)))).collect();
    // Because of whom one of the new ones comes: the recipes it's from, or that need it.
    let blame = |why: Fail, names: &[&str]| {
        // It may have been asked for by the name of a group.
        if let Some(n) = names.iter().find(|n| targets.iter().any(|t| t == *n)) { return No { why, of: own.iter().filter(|o| o == n || groups.iter().any(|g| g.0 == **o && g.1 == **n)).cloned().collect() }; }
        let to: Vec<&str> = p.aur.iter().filter(|a| a.packages.iter().any(|q| names.contains(&q.0.as_str())) || a.recipe.info.needs(&a.names()).iter().any(|d| new.iter().any(|n| names.contains(&n.name.as_str()) && n.serves(d)))).map(|a| a.recipe.base.as_str()).collect();
        No { of: lead(&p.aur, &asked, &to), why }
    };
    if !half.is_empty() { return Err(blame(Fail::Outdated(half.clone()), &half.iter().map(String::as_str).collect::<Vec<_>>())); }
    for (n, a) in new.iter().enumerate() { if let Some(b) = new[n + 1..].iter().find(|b| is_against(a, b)) { return Err(blame(Fail::Conflict(a.name.clone(), b.name.clone()), &[&b.name])); } }
    let gone = pacman::conflicts(&new, &l);
    // What a new one needs is there, but goes for another one, or for a newer one of itself.
    let is_lost = |d: &str| !new.iter().any(|n| n.serves(d)) && l.iter().any(|l| l.serves(d)) && !l.iter().any(|l| l.serves(d) && !new.iter().any(|n| n.name == l.name) && !gone.iter().any(|g| g.0.name == l.name));
    if let Some((n, d)) = new.iter().flat_map(|n| n.depends.iter().map(move |d| (n, d))).find(|x| is_lost(x.1)) { return Err(blame(Fail::Needs { what: clean(d), by: n.name.clone() }, &[&n.name])); }
    // The same goes for what it's built with, unless that only goes once it's built.
    let earlier = |n: &Local, i: usize| !p.aur[i..].iter().any(|a| a.packages.iter().any(|q| q.0 == n.name));
    for (i, a) in p.aur.iter().enumerate() {
        let tools: Vec<String> = a.recipe.info.needs(&a.names()).into_iter().filter(|d| is_lost(d)).collect();
        if let Some((l, n)) = gone.iter().filter(|g| tools.iter().any(|d| g.0.serves(d))).find_map(|(l, _)| Some((l, new.iter().find(|n| earlier(n, i) && is_against(n, l))?))) { return Err(blame(Fail::Conflict(n.name.clone(), l.name.clone()), &[&n.name])); }
    }
    // One that was asked for as well doesn't go for another.
    if let Some((l, by)) = gone.iter().find(|g| p.current.iter().any(|c| c.name == g.0.name)) { return Err(blame(Fail::Conflict(by.clone(), l.name.clone()), &[by])); }
    let broken = pacman::broken(&new, &gone.iter().map(|g| g.0.clone()).collect::<Vec<_>>(), &l);
    if !broken.is_empty() {
        let lost: Vec<&String> = l.iter().filter(|l| broken.contains(&l.name)).flat_map(|l| &l.depends).filter(|d| !new.iter().any(|n| n.serves(d))).collect();
        let by = |o: &Local| gone.iter().find(|g| g.0.name == o.name).map_or_else(|| new.iter().find(|n| n.name == o.name).map(|n| n.name.as_str()), |g| Some(g.1.as_str()));
        let old: Vec<&Local> = l.iter().filter(|o| lost.iter().any(|d| o.serves(d))).collect();
        let why = Fail::Breaks { broken, gone: old.iter().filter(|o| gone.iter().any(|g| g.0.name == o.name)).map(|o| o.name.clone()).collect() };
        return Err(blame(why, &old.into_iter().filter_map(by).collect::<Vec<_>>()));
    }
    let recipe = |n: &str| p.aur.iter().find(|a| a.packages.iter().any(|q| q.0 == n)).map(|a| &a.recipe);
    // What goes again after the build takes nobody's place.
    let stays = |n: &str| p.repository.iter().map(|q| (&q.item.name, q.why)).chain(p.aur.iter().flat_map(|a| &a.packages).map(|q| (&q.0, q.1))).any(|q| q.0 == n && q.1 != For::Build);
    let takes = |n: &str, l: &Local| stays(n) && (instead.iter().any(|i| i.0 == n && i.1.iter().any(|r| fits(&l.name, &l.version, &[], r))) || recipe(n).is_some_and(|r| !r.info.packages().any(|q| q == l.name) && noted(&l.name, &l.version, "BASE").as_deref() == Some(&r.base)) && pacman::foreign().contains(&l.name));
    let remove: Vec<Gone> = gone.into_iter().map(|(l, by)| { let own = new.iter().find(|n| is_against(n, &l) && takes(&n.name, &l)); Gone { automatic: own.is_some(), by: own.map_or(by, |n| n.name.clone()), name: l.name, version: l.version } }).collect();
    if ask.o.keeps && let Some(why) = unasked(&remove) { let Fail::Removes { by, .. } = &why else { return Err(why.into()) }; let by = by.clone(); return Err(blame(why, &[&by])); }
    p.remove = remove;
    let borrowed = if p.asdeps { root::borrowed() } else { HashMap::new() };
    if !w.renew { p.mark = p.current.iter().filter(|c| l.iter().any(|l| l.name == c.name && pacman::is_for_others(l)) && (!p.asdeps || borrowed.contains_key(&c.name))).cloned().collect(); }
    Ok(p)
}
/// Whether that one is there because the user wants it.
fn is_own(l: &[Local], n: &str) -> bool { l.iter().any(|l| l.name == n && !pacman::is_for_others(l)) }
/// Which of these can't go without somebody having said so.
pub fn unasked(v: &[Gone]) -> Option<Fail> { let by = &v.iter().find(|g| !g.automatic)?.by; Some(Fail::Removes { by: by.clone(), gone: v.iter().filter(|g| !g.automatic && g.by == *by).map(|g| g.name.clone()).collect() }) }
/// What pacman would install for all these. `picks` are what's to be taken for something that's needed.
fn with(targets: &[String], more: &[String], picks: &[(String, String)]) -> Result<Vec<pacman::Far>, Fail> {
    if targets.is_empty() && more.is_empty() { return Ok(vec![]); }
    let mut taken: Vec<&(String, String)> = picks.iter().filter(|p| more.contains(&p.0)).collect();
    loop {
        let what: Vec<String> = targets.iter().chain(more.iter().filter(|d| !taken.iter().any(|p| p.0 == **d))).chain(taken.iter().map(|p| &p.1)).cloned().collect();
        let v = pacman::plan(&what)?;
        let new: Vec<_> = picks.iter().filter(|p| !taken.contains(p) && v.iter().any(|f| f.local.depends.contains(&p.0))).collect();
        if new.is_empty() { return Ok(v); }
        taken.extend(new);
    }
}
/// Where something else would do as well as what's in `v`. What's called like what's needed is no question, nor is what's there already.
fn choices(v: &[pacman::Far], more: Vec<(String, String)>, l: &[Local], offers: &mut dyn FnMut() -> Vec<(String, Local)>) -> Vec<Choice> {
    let mut needs: Vec<(String, String)> = vec![];
    for (d, by) in more.into_iter().chain(v.iter().flat_map(|f| f.local.depends.iter().map(|d| (d.clone(), f.item.name.clone())))) {
        if !needs.iter().any(|n| n.0 == d) && !v.iter().any(|f| f.item.name == wish(&d).0) && !l.iter().any(|l| l.serves(&d)) { needs.push((d, by)); }
    }
    // Mostly there's nothing to ask, and it takes a while.
    let offers = if needs.is_empty() { vec![] } else { offers() };
    let mut out: Vec<Choice> = vec![];
    for (need, by) in needs {
        let mut from: Vec<Offer> = vec![];
        for (r, l) in &offers { if l.serves(&need) && !from.iter().any(|o| o.name == l.name) { from.push(Offer { repo: r.clone(), name: l.name.clone(), version: l.version.clone(), votes: 0 }); } }
        let Some(i) = from.iter().position(|o| v.iter().any(|f| f.item.name == o.name)) else { continue };
        let first = from.remove(i);
        from.insert(0, first);
        if from.len() > 1 && !out.iter().any(|c| c.from == from) { out.push(Choice { need, by, from }); }
    }
    out
}
/// Whether any of these is something new, or why it can't be had and what it's called.
fn fetch(parts: &mut Vec<Part>, v: &[Found], ask: &Ask) -> Result<bool, (Fail, String)> {
    let mut new: Vec<Found> = vec![];
    for f in v { if !new.iter().any(|n| n.base == f.base) && !parts.iter().any(|p| p.recipe.base == f.base) { new.push(f.clone()); } }
    if parts.len() + new.len() > MANY { return Err((Fail::Many, String::new())); }
    let mut got = vec![];
    for (f, r) in new.iter().zip(ask.fetch(&new)) { got.push(r.map_err(|e| (e, f.name.clone()))?); }
    let mut more = false;
    for f in v { let r = got.iter().position(|r| r.base == f.base).map(|i| got.swap_remove(i)); more |= take(parts, r, &f.base, &f.name); }
    Ok(more)
}

impl Plan {
    /// Whether what was there when it was planned still is. If it isn't, it has to be planned anew.
    pub fn is_still(&self) -> bool { let l = pacman::locals(); self.current.iter().all(|c| l.iter().any(|l| l.name == c.name)) }
    /// Whether all of it is there already.
    pub fn is_done(&self) -> bool {
        let (l, borrowed) = (pacman::locals(), root::borrowed());
        let has = |n: &str| l.iter().find(|l| l.name == n && (!pacman::is_for_others(l) || self.asdeps && !borrowed.contains_key(n)));
        self.current.iter().all(|c| l.iter().any(|l| l.name == c.name)) && self.mark.iter().all(|m| has(&m.name).is_some()) && self.repository.iter().filter(|p| p.why == For::Asked).all(|p| has(&p.item.name).is_some())
            && self.aur.iter().all(|p| p.packages.iter().filter(|n| n.1 == For::Asked).all(|n| has(&n.0).is_some_and(|l| !self.rebuild && p.recipe.info.moving().is_empty() && !is_behind(&l.version, &p.recipe.info.version))))
    }
    /// Why it can't be done if nothing that's installed may go for a new one, but for what pacman itself would replace: see [`Options::keeps`].
    pub fn unasked(&self) -> Option<Fail> { unasked(&self.remove) }
    /// What building all of it takes that isn't there just now, and that none of its recipes makes. What was there when it was planned may have been removed since.
    pub fn lacks(&self) -> Vec<String> { needs(&self.aur, &pacman::locals()).into_iter().map(|n| n.0).collect() }
    /// The same for these parts only, as pacman is to be asked for it: by their own words, so that it can ask who's to provide something, or as it was planned if it would take something else by now.
    pub fn wants(&self, parts: &[usize]) -> Result<Vec<String>, Fail> {
        let (l, mut v) = (pacman::locals(), vec![]);
        for d in parts.iter().flat_map(|n| lacking(&self.aur[*n], &self.aur, &l)) { if !v.contains(&d) { v.push(d); } }
        if pacman::plan(&v)?.iter().all(|f| self.repository.iter().any(|p| p.item.name == f.item.name)) { return Ok(v); }
        Ok(self.repository.iter().filter(|p| p.why != For::Asked && !l.iter().any(|l| l.name == p.item.name)).map(|p| p.item.name.clone()).collect())
    }
    /// How much there is to download from pacman's repositories.
    pub fn download(&self) -> u64 { self.repository.iter().map(|p| p.size).sum() }
    /// The same without what these recipes make and what was asked for and needs that. Nobody is asked for anything, and there's nothing in it that isn't in this one. That's `Changed` if it can't be so any more.
    pub fn without(&self, bases: &[&str], o: &Options, stop: &AtomicBool) -> Result<Plan, Fail> {
        let asked: Vec<String> = self.aur.iter().flat_map(|p| &p.packages).filter(|n| n.1 == For::Asked).map(|n| n.0.clone()).collect();
        let go = lead(&self.aur, &asked, bases);
        let names: Vec<String> = self.names.iter().filter(|n| !go.contains(n)).cloned().collect();
        // What was taken where something else would have done is taken again.
        let prefer = self.repository.iter().map(|p| p.item.name.clone()).collect();
        let (room, o) = (Room::new(&o.cache)?, Options { vaur: self.vaur, sandbox: self.sandbox, rebuild: self.rebuild, prefer, ..o.clone() });
        let ask = Ask::alone(&o, &room, stop, self.aur.iter().map(|p| &p.recipe));
        // So is which of them there's something newer of.
        ask.known().moved.extend(self.current.iter().map(|c| (c.name.clone(), State::Same)).chain(asked.iter().map(|n| (n.clone(), State::New(String::new())))));
        let mut p = planned(Wish { names: &names, far: &asked, renew: false, asdeps: self.asdeps, partial: false }, &ask)?;
        // Somebody may have begun to build with one of them since.
        if self.asdeps { p.mark.retain(|m| self.has_mark(m)); }
        if !p.is_within(self) { return Err(Fail::Changed); }
        let choices = self.choices.iter().filter(|c| p.repository.iter().any(|q| q.item.name == c.from[0].name) || p.aur.iter().any(|a| a.packages.iter().any(|q| q.0 == c.from[0].name))).cloned().collect();
        Ok(Plan { left: self.left.clone(), unchecked: self.unchecked.clone(), choices, ..p })
    }
    /// Whether it does nothing the other one doesn't.
    fn is_within(&self, o: &Plan) -> bool {
        // What was to go again afterwards doesn't stay.
        let fits = |a: For, b: For| a == b || a == For::Build || b == For::Asked;
        self.repository.iter().all(|p| o.repository.iter().any(|q| q.item == p.item && fits(p.why, q.why)))
            && self.aur.iter().all(|a| o.aur.iter().any(|b| b.recipe == a.recipe && a.packages.iter().all(|p| b.packages.iter().any(|q| q.0 == p.0 && fits(p.1, q.1)))))
            && self.remove.iter().all(|g| o.remove.iter().any(|h| (&h.name, &h.version) == (&g.name, &g.version)))
            && self.mark.iter().all(|m| o.has_mark(m))
    }
    /// Whether that one is to stay by what was asked for.
    fn has_mark(&self, m: &Item) -> bool { self.mark.iter().any(|n| n.name == m.name) || self.repository.iter().any(|p| p.item.name == m.name && p.why == For::Asked) }
    /// What an installed one has to go for stays there even if what needs it can't be built, or neither of them would be left. Whatever takes its place becomes what that was, as with pacman.
    fn reason(&self, n: &str, w: For, is_own: &dyn Fn(&str) -> bool) -> Reason {
        if w == For::Asked { return if self.asdeps { Reason::Other } else { Reason::Own }; }
        let old: Vec<&Gone> = self.remove.iter().filter(|g| w == For::Needed && g.by == n).collect();
        if old.is_empty() { Reason::Aside } else if old.iter().any(|g| g.automatic && is_own(&g.name)) { Reason::Own } else { Reason::Other }
    }
    /// What has to be run as root before anything is built, if there's something: installs what's from pacman's repositories, and marks what's there already.
    pub fn before(&self) -> Option<Action<'_>> {
        let l = if self.remove.is_empty() { vec![] } else { pacman::locals() };
        let a = Action { mark: self.mark.iter().map(|m| (m.clone(), self.reason(&m.name, For::Asked, &|_| false))).collect(), want: self.repository.iter().map(|p| (p.item.clone(), self.reason(&p.item.name, p.why, &|n| is_own(&l, n)))).collect(), files: vec![], plan: self.repository.iter().map(|p| p.item.clone()).collect(), gone: self.remove.clone() };
        (!a.want.is_empty() || !a.mark.is_empty()).then_some(a)
    }
    /// What has to be run as root once the packages of this part are built. That's nothing if it has none that stay, if they're there already, or if they can't be there before a later part is.
    pub fn after<'a>(&self, n: usize, built: &'a [Built]) -> Option<Action<'a>> {
        let l = pacman::locals();
        let before = if n == 0 { vec![] } else { self.ready(n - 1, built, &l) };
        let files: Vec<&Built> = self.ready(n, built, &l).into_iter().filter(|b| !before.iter().any(|o| std::ptr::eq(*o, *b))).collect();
        let want: Vec<(Item, Reason)> = files.iter().map(|b| (Item { repo: "local".into(), name: b.local.name.clone(), version: b.local.version.clone() }, self.reason(&b.local.name, self.why(b), &|n| is_own(&l, n)))).collect();
        (!files.is_empty()).then(|| Action { mark: vec![], plan: want.iter().map(|w| w.0.clone()).collect(), want, files, gone: self.remove.clone() })
    }
    /// Which of the other parts this one needs, to be built or to run.
    pub fn needs(&self, n: usize) -> Vec<usize> { others(&self.aur, n, &self.aur[n].recipe.info.needs(&self.aur[n].names())) }
    /// What can be installed of all that's built.
    pub fn done<'a>(&self, built: &'a [Built]) -> Vec<&'a Built> { if self.aur.is_empty() { vec![] } else { self.ready(self.aur.len() - 1, built, &pacman::locals()) } }
    /// What of that has to be installed before this part can be built, with what it needs itself. That's nothing in a sandbox, where it's there without being installed.
    pub fn awaits<'a>(&self, n: usize, built: &'a [Built]) -> Vec<&'a Built> {
        if self.sandbox || n == 0 { return vec![]; }
        let (mut needs, mut rest, mut out) = (self.aur[n].recipe.info.needs(&self.aur[n].names()), self.ready(n - 1, built, &pacman::locals()), vec![]);
        while let Some(i) = rest.iter().position(|b| needs.iter().any(|d| b.local.serves(d))) { let b = rest.remove(i); needs.extend(b.local.depends.iter().cloned()); out.push(b); }
        out
    }
    /// Of the packages of the parts up to this one those that can be installed by then and aren't yet.
    fn ready<'a>(&self, n: usize, built: &'a [Built], l: &[Local]) -> Vec<&'a Built> {
        let built: Vec<&Built> = built.iter().filter(|b| self.aur[..=n].iter().any(|p| p.recipe.base == b.base)).collect();
        let mut now: Vec<&Built> = built.iter().filter(|b| !self.sandbox || self.why(b) == For::Asked).copied().collect();
        // What those need to run and was built as well comes along.
        let mut i = 0;
        while i < now.len() { for b in &built { if !now.iter().any(|n| std::ptr::eq(*n, *b)) && now[i].local.depends.iter().any(|d| b.local.serves(d)) { now.push(b); } } i += 1; }
        // Nothing goes back to an older version on its own. What's made from the last state of a project may have changed without a new one.
        let moves = |b: &Built| self.aur.iter().any(|p| p.recipe.base == b.base && !p.recipe.info.moving().is_empty());
        now.retain(|b| self.rebuild && self.why(b) == For::Asked || l.iter().find(|l| l.name == b.local.name).is_none_or(|l| is_behind(&l.version, &b.local.version) || l.version == b.local.version && self.why(b) == For::Asked && moves(b)));
        // What isn't there yet, whether it's still to be built or couldn't be.
        let later: Vec<Local> = self.aur.iter().flat_map(|p| p.packages.iter().filter(|q| !built.iter().any(|b| b.local.name == q.0)).map(|q| p.recipe.info.as_local(&q.0))).collect();
        let keep = together(&now.iter().map(|b| &b.local).collect::<Vec<_>>(), &later, l);
        now.into_iter().zip(keep).filter(|b| b.1).map(|b| b.0).collect()
    }

    fn list(&self) -> Json {
        let of = |i: &Item| [("name", (&i.name).into()), ("version", (&i.version).into())];
        let own = |v: &[String]| Json::List(v.iter().map(Json::from).collect());
        [
            ("format", FORMAT.into()), ("vaur", self.vaur.into()), ("sandbox", self.sandbox.into()), ("asdeps", self.asdeps.into()), ("rebuild", self.rebuild.into()), ("names", own(&self.names)), ("current", self.current.iter().map(|i| of(i).into()).collect::<Vec<_>>().into()), ("mark", self.mark.iter().map(|i| of(i).into()).collect::<Vec<_>>().into()),
            ("repository", self.repository.iter().map(|p| { let [n, v] = of(&p.item); [("repo", (&p.item.repo).into()), n, v, ("size", p.size.into()), ("for", p.why.name().into())].into() }).collect::<Vec<_>>().into()),
            ("aur", self.aur.iter().enumerate().map(|(i, p)| {
                let r = &p.recipe;
                let (danger, why) = r.verdict.danger();
                [("base", (&r.base).into()), ("version", (&r.info.version).into()), ("moving", r.is_moving().into()), ("url", (&r.url).into()), ("commit", (&r.commit).into()), ("verdict", r.verdict.name().into()), ("danger", u64::from(danger).into()), ("reason", why.into()),
                    ("packages", p.packages.iter().map(|n| [("name", (&n.0).into()), ("for", n.1.name().into())].into()).collect::<Vec<_>>().into()),
                    ("needs", self.needs(i).into_iter().map(|n| Json::from(&self.aur[n].recipe.base)).collect::<Vec<_>>().into()),
                    ("files", r.files.iter().map(|f| [("path", (&f.path).into()), ("size", (f.bytes.len() as u64).into()), ("runs", f.runs.into())].into()).collect::<Vec<_>>().into())].into()
            }).collect::<Vec<_>>().into()),
            ("remove", self.remove.iter().map(|g| [("name", (&g.name).into()), ("version", (&g.version).into()), ("by", (&g.by).into()), ("automatic", g.automatic.into())].into()).collect::<Vec<_>>().into()),
        ].into()
    }
    /// Stands for all of it, with every byte of every file.
    pub fn id(&self) -> Result<String, Fail> { let list = self.list().write(); sum(std::iter::once(list.as_bytes()).chain(self.aur.iter().flat_map(|p| p.recipe.files.iter().map(|f| f.bytes.as_slice())))) }
    /// All of it but what's in the files, for other programs.
    pub fn json(&self) -> Result<Json, Fail> {
        let mut j = self.whole()?;
        if let Json::Map(m) = &mut j && let Some(Json::List(v)) = m.iter_mut().find(|e| e.0 == "aur").map(|e| &mut e.1) {
            for (j, p) in v.iter_mut().zip(&self.aur) { if let (Json::Map(m), Some(h)) = (j, &p.recipe.history) { m.push(("history".into(), h.json())); m.push(("about".into(), p.recipe.about.clone().unwrap_or(Json::Null))); } }
        }
        Ok(j)
    }
    /// The same as it's saved.
    fn whole(&self) -> Result<Json, Fail> {
        let Json::Map(mut m) = self.list() else { return Err(Fail::Changed) };
        let l = pacman::locals();
        if let Some(Json::List(v)) = m.iter_mut().find(|e| e.0 == "aur").map(|e| &mut e.1) {
            for (j, p) in v.iter_mut().zip(&self.aur) { if let Json::Map(m) = j { m.push(("lacks".into(), lacking(p, &self.aur, &l).iter().map(Json::from).collect::<Vec<_>>().into())); } }
        }
        m.splice(1..1, [("id".to_owned(), (&self.id()?).into()), ("download".into(), self.download().into())]);
        m.push(("left".into(), self.left.iter().map(|(n, why)| [("name", n.into()), ("error", why.json())].into()).collect::<Vec<_>>().into()));
        let offer = |o: &Offer| [("repo", (&o.repo).into()), ("name", (&o.name).into()), ("version", (&o.version).into()), ("votes", o.votes.into())].into();
        m.push(("choices".into(), self.choices.iter().map(|c| [("need", (&c.need).into()), ("by", (&c.by).into()), ("from", c.from.iter().map(offer).collect::<Vec<_>>().into())].into()).collect::<Vec<_>>().into()));
        m.push(("unchecked".into(), self.unchecked.iter().map(Json::from).collect::<Vec<_>>().into()));
        Ok(Json::Map(m))
    }
    /// Puts all of it into a folder that's new or empty: each recipe in one called like it, and `plan.json`.
    pub fn save(&self, d: &Path) -> Result<(), Fail> {
        fs::create_dir_all(d).map_err(|e| at(d, e))?;
        if fs::read_dir(d)?.next().is_some() { return Err(std::io::Error::from_raw_os_error(libc::ENOTEMPTY).into()); }
        for p in &self.aur { fs::create_dir(d.join(&p.recipe.base))?; p.recipe.write(&d.join(&p.recipe.base))?; }
        Ok(fs::write(d.join(LIST), self.whole()?.write() + "\n")?)
    }
    /// Reads it back, if it's still just what was saved. With `id` it also has to be that one. `left`, `choices` and `unchecked` are empty then: they do nothing, and `id` doesn't stand for them, so whoever wants to show them keeps them from when it was planned.
    pub fn load(d: &Path, id: Option<&str>) -> Result<Plan, Fail> {
        use std::io::Read;
        let mut s = String::new();
        fs::File::open(d.join(LIST)).map_err(|e| at(&d.join(LIST), e))?.take(LONG).read_to_string(&mut s)?;
        let j = Json::read(&s).ok_or(Fail::Changed)?;
        let p = Self::read(&j, d).ok_or(Fail::Changed)?;
        let now = p.id()?;
        if j.text("id") != Some(&now) || id.is_some_and(|i| i != now) { return Err(Fail::Changed); }
        Ok(p)
    }
    fn read(j: &Json, d: &Path) -> Option<Plan> {
        let item = |j: &Json, repo: &str| Item::read(&format!("{repo} {} {}", j.text("name")?, j.text("version")?));
        if j.number("format") != Some(FORMAT as f64) { return None; }
        Some(Plan {
            vaur: j.is("vaur"), sandbox: j.is("sandbox"), asdeps: j.is("asdeps"), rebuild: j.is("rebuild"),
            mark: j.list("mark").iter().map(|c| item(c, "local")).collect::<Option<_>>()?,
            names: j.list("names").iter().map(|n| if let Json::Text(n) = n { is_name(n).then(|| n.clone()) } else { None }).collect::<Option<_>>()?,
            current: j.list("current").iter().map(|c| item(c, "local")).collect::<Option<_>>()?,
            repository: j.list("repository").iter().map(|p| Some(Package { item: item(p, p.text("repo")?)?, size: p.number("size")? as u64, why: For::read(p)? })).collect::<Option<_>>()?,
            aur: j.list("aur").iter().map(|p| {
                let (base, commit) = (p.text("base").filter(|b| is_name(b))?, p.text("commit").filter(|c| is_commit(c))?);
                let verdict = match p.text("verdict")? { "safe" => Verdict::Safe { danger: p.number("danger").map(|n| n as u8).filter(|n| *n > 0) }, "unsafe" => Verdict::Unsafe { danger: p.number("danger")? as u8, why: p.text("reason")?.into() }, "new" => Verdict::New, _ => Verdict::Unknown };
                let recipe = Recipe::new(recipe::read(&d.join(base))?, p.text("url")?.into(), commit.into(), verdict).filter(|r| r.base == base)?;
                let packages = p.list("packages").iter().map(|n| Some((recipe.info.packages().find(|o| n.text("name") == Some(o))?.to_owned(), For::read(n)?))).collect::<Option<_>>()?;
                Some(Part { recipe: Arc::new(recipe), packages })
            }).collect::<Option<_>>()?,
            left: vec![], unchecked: vec![], choices: vec![],
            remove: j.list("remove").iter().map(|g| { let i = item(g, "local")?; Some(Gone { name: i.name, version: i.version, by: g.text("by")?.into(), automatic: g.is("automatic") }) }).collect::<Option<_>>()?,
        })
    }
}
/// The SHA-256 sum of all these one after the other.
pub fn sum<'a>(v: impl Iterator<Item = &'a [u8]>) -> Result<String, Fail> {
    let mut c = command("/usr/bin/sha256sum").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    // It says nothing before it has all of it.
    if let Some(mut i) = c.stdin.take() { for b in v { i.write_all(b)?; } }
    summed(c.wait_with_output()?)
}
pub fn sum_of(f: fs::File) -> Result<String, Fail> { summed(command("/usr/bin/sha256sum").stdin(f).output()?) }
fn summed(o: std::process::Output) -> Result<String, Fail> { String::from_utf8_lossy(&o.stdout).split(' ').next().filter(|s| is_sum(s)).map(str::to_owned).ok_or_else(|| Fail::Other("sha256sum".into())) }

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::pacman::tests::l;
    use crate::recipe::tests::{knows, made, recipe};
    pub fn part(name: &str, more: &str) -> Part { Part { recipe: recipe(name, more).into(), packages: vec![(name.into(), For::Build)] } }

    /// Somebody has read it, so nothing else may be built, whatever the AUR has by now.
    #[test]
    fn it_is_the_recipe_that_was_handed_in() {
        let t = tempfile::tempdir().unwrap();
        let read = Arc::new(made("pkgbase = simaur-test\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\npkgname = simaur-test\n", "package() { echo read; }\n"));
        let of = |recipes| {
            let o = Options { aur: "https://127.0.0.1:9".into(), vaur: false, recipes, ..Options::new(t.path().into()) };
            let (room, stop) = (Room::new(&o.cache).unwrap(), AtomicBool::new(false));
            let ask = Ask::new(&o, &room, &stop).unwrap();
            knows(&ask, "simaur-test", "2-1");
            planned(Wish { names: &["simaur-test".into()], far: &[], renew: false, asdeps: false, partial: false }, &ask)
        };
        let p = of(vec![recipe("other", "").into(), read.clone()]).unwrap();
        assert!(p.aur.len() == 1 && Arc::ptr_eq(&p.aur[0].recipe, &read), "{p:?}");
        assert_eq!(of(vec![]), Err(Fail::Offline));
    }
    #[test]
    fn what_is_built_first_and_what_stays() {
        let v = vec![part("app", "\tdepends = lib>=1\n\tmakedepends = tool"), part("tool", "\tdepends = under"), part("under", ""), part("lib", "\tmakedepends = tool\n\tdepends = there")];
        let mut v = in_order(v).unwrap();
        let of = |v: &[Part]| v.iter().map(|p| format!("{} {}", p.recipe.base, p.packages[0].1.name())).collect::<Vec<_>>().join(", ");
        mark(&mut v, &["app".into()], &[]);
        assert_eq!(of(&v), "under build, tool build, lib needed, app asked");
        // What it needs is there already.
        mark(&mut v, &["app".into()], &[l("lib", "2", &[], &[], &[])]);
        assert_eq!(of(&v), "under build, tool build, lib build, app asked");
        assert_eq!(in_order(vec![part("over", "\tdepends = a"), part("a", "\tmakedepends = b"), part("b", "\tmakedepends = a"), part("c", "")]), Err(Fail::Cycle(vec!["a".into(), "b".into()])));
        // To run, they may need each other, but whoever is built with one of them needs it before.
        assert_eq!(of(&in_order(vec![part("over", "\tdepends = a"), part("a", "\tdepends = b\n\tmakedepends = tool"), part("b", "\tdepends = a"), part("tool", "")]).unwrap()), "tool build, a build, b build, over build");
        assert_eq!(of(&in_order(vec![part("a", "\tmakedepends = b"), part("b", "\tdepends = a")]).unwrap()), "b build, a build");
        // One that needs an older one of itself, and a newer one of another than there is.
        assert_eq!(of(&in_order(vec![part("b", "\tdepends = a>=3"), part("a", "\tmakedepends = a")]).unwrap()), "b build, a build");
    }
    #[test]
    fn where_something_else_would_do() {
        let far = |name: &str, depends: &[&str], provides: &[&str]| pacman::Far { item: Item { repo: "extra".into(), name: name.into(), version: "1".into() }, size: 0, file: String::new(), replaces: vec![], local: l(name, "1", &[], provides, depends) };
        let offers: Vec<(String, Local)> = [("extra", "java11", "java=11"), ("extra", "java17", "java=17"), ("own", "java17", "java=17"), ("own", "java21", "java=21"), ("extra", "one", "only")].iter().map(|o| (o.0.to_owned(), l(o.1, "1", &[], &[o.2], &[]))).collect();
        let of = |v: &[pacman::Far], more: &[(&str, &str)], have: &[Local]| choices(v, more.iter().map(|m| (m.0.into(), m.1.into())).collect(), have, &mut || offers.clone()).iter().map(|c| format!("{} {}: {}", c.need, c.by, c.from.iter().map(|o| format!("{}/{}", o.repo, o.name)).collect::<Vec<_>>().join(" "))).collect::<Vec<_>>().join(", ");
        let v = [far("app", &["java>=17", "one", "only"], &[]), far("java17", &[], &["java=17"]), far("one", &[], &["only"])];
        assert_eq!(of(&v, &[], &[]), "java>=17 app: extra/java17 own/java21");
        assert_eq!(of(&v, &[("java", "mine")], &[]), "java mine: extra/java17 extra/java11 own/java21, java>=17 app: extra/java17 own/java21");
        assert_eq!((of(&v, &[], &[l("java25", "1", &[], &["java=25"], &[])]), of(&[far("java", &[], &[]), far("app", &["java"], &[])], &[], &[])), (String::new(), String::new()));
    }
    #[test]
    fn because_of_whom() {
        let v = [part("app", "\tdepends = lib>=1"), part("lib", "\tmakedepends = tool"), part("tool", ""), part("other", "\tdepends = lib2"), part("alone", "")];
        let of = |to: &[&str]| lead(&v, &["app".into(), "other".into(), "tool".into(), "alone".into()], to).join(" ");
        assert_eq!((of(&["tool"]), of(&["lib"]), of(&["alone", "app"]), of(&["other"]), of(&["nothing"])), ("app tool".into(), "app".into(), "app alone".into(), "other".into(), String::new()));
    }
    #[test]
    fn what_is_not_there() {
        let v = [part("a", "\tdepends = b\n\tmakedepends = cmake\n\tdepends = gone>1"), part("b", "\tdepends = cmake")];
        let of = |v: &[Part], l: &[Local]| needs(v, l).into_iter().map(|n| format!("{} {}", n.0, n.1)).collect::<Vec<_>>().join(", ");
        assert_eq!(of(&v, &[l("gone", "1", &[], &[], &[])]), "gone>1 a, cmake a, fakeroot a, binutils a");
        assert_eq!((of(&v, &[l("x", "1", &[], &["gone=2", "cmake"], &[]), l("binutils", "1", &[], &[], &[]), l("fakeroot", "1", &[], &[], &[])]), of(&[], &[])), (String::new(), String::new()));
        // Something of it is compiled.
        assert_eq!(of(&[part("a", ""), part("b", "\tsource = git+https://x/b.git")], &[]), "git b, base-devel a");
    }
    fn whole() -> Plan {
        let item = |r: &str, n: &str| Item { repo: r.into(), name: n.into(), version: "1-1".into() };
        let mut two = Part { recipe: made("pkgbase = two\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\npkgname = two\n\tdepends = lib\n\npkgname = two-more\n", "package_two() { :; }\n").into(), packages: vec![("two".into(), For::Asked), ("two-more".into(), For::Needed)] };
        let r = Arc::make_mut(&mut two.recipe);
        r.verdict = Verdict::Unsafe { danger: 8, why: "it \"does\"\nthings".into() };
        r.files.push(recipe::File { path: "keys/pgp/a.asc".into(), bytes: vec![0, 255], runs: true });
        r.files.sort_by(|a, b| a.path.cmp(&b.path));
        Plan { vaur: true, names: vec!["two".into(), "gtk3".into()], current: vec![item("local", "gtk3")], mark: vec![item("local", "gtk3")], left: vec![], unchecked: vec![], choices: vec![], asdeps: false, rebuild: true, repository: vec![Package { item: item("extra", "lib"), size: 7, why: For::Needed }, Package { item: item("core", "gcc"), size: 9, why: For::Build }], aur: vec![part("tool", ""), two], remove: vec![Gone { name: "old".into(), version: "0-1".into(), by: "two".into(), automatic: false }], sandbox: true }
    }
    #[test]
    fn it_comes_back_as_it_was() {
        let t = tempfile::tempdir().unwrap();
        let (p, d) = (whole(), t.path().join("a/b"));
        p.save(&d).unwrap();
        let id = p.id().unwrap();
        assert_eq!((Plan::load(&d, None).unwrap(), Plan::load(&d, Some(&id)).unwrap()), (p.clone(), p.clone()));
        assert!(p.save(&d).is_err() && Plan::load(&d, Some("x")) == Err(Fail::Changed) && Plan::load(t.path(), None).is_err());
        assert_eq!(p.json().unwrap().number("download"), Some(16.0));
        let q = Plan { aur: vec![part("tool", "\tdepends = two"), p.aur[1].clone(), part("app", "\tdepends = lib\n\tmakedepends = tool")], ..p.clone() };
        assert_eq!(q.json().unwrap().list("aur").iter().map(|a| Json::List(a.list("needs").to_vec()).write()).collect::<Vec<_>>(), ["[\"two\"]", "[]", "[\"tool\"]"]);
        // Whatever is different, it isn't that one any more.
        let list = fs::read_to_string(d.join(LIST)).unwrap();
        let put = |f: &str, s: &[u8]| fs::write(d.join(f), s).unwrap();
        for (f, s) in [("two/PKGBUILD", b"package_two() { evil; }\n".as_slice()), ("two/keys/pgp/a.asc", &[0]), ("two/more", b""), ("tool/.SRCINFO", b"")] {
            let old = fs::read(d.join(f)).ok();
            put(f, s);
            assert_eq!(Plan::load(&d, None), Err(Fail::Changed), "{f}");
            match old { Some(o) => put(f, &o), None => fs::remove_file(d.join(f)).unwrap() }
        }
        for (a, b) in [("\"asked\"", "\"build\""), ("\"unsafe\"", "\"safe\""), ("\"lib\"", "\"evil\""), ("\"two-more\"", "\"x\""), ("\"base\":\"two\"", "\"base\":\"../two\""), ("\"format\":1", "\"format\":2"), ("\"automatic\":false", "\"automatic\":true"), ("{", "")] { assert!(list.contains(a)); put(LIST, list.replacen(a, b, 1).as_bytes()); assert_eq!(Plan::load(&d, None), Err(Fail::Changed), "{a}"); }
        put(LIST, list.as_bytes());
        assert!(Plan::load(&d, None).is_ok());
    }
    #[test]
    fn those_that_are_in_the_way() {
        // Which can't be at all, which can't be together, and what's wrong with everybody.
        let of = |all: &str, bad: &[&str], not: &[(&str, &str)], end: &str| {
            let (v, mut n, mut kept, mut best, mut left) = (all.split(' ').map(str::to_owned).collect::<Vec<_>>(), 0, vec![], String::new(), vec![]);
            let r = fill(&mut kept, &v, &mut best, &mut left, &mut |v: &[String]| {
                n += 1;
                let has = |n: &str| v.iter().any(|v| v == n);
                if has(end) { return Err(Fail::Offline.into()); }
                match bad.iter().find(|b| has(b)) { Some(b) => Err(Fail::Recipe((*b).into()).into()), None => match not.iter().find(|p| has(p.0) && has(p.1)) { Some(p) => Err(Fail::Conflict(p.0.into(), p.1.into()).into()), None => Ok(v.join(" ")) } }
            });
            (r, best == kept.join(" "), best, left.into_iter().map(|l| format!("{} {}", l.0, l.1.kind().0)).collect::<Vec<_>>().join(", "), n)
        };
        assert_eq!(of("a b c d e f g h", &["c"], &[("a", "h")], "-"), (Ok(()), true, "a b d e f g".into(), "c recipe, h conflict".into(), 11));
        assert_eq!(of("a b", &["a", "b"], &[], "-"), (Ok(()), true, String::new(), "a recipe, b recipe".into(), 3));
        assert_eq!(of("a b c", &["a"], &[], "c").0, Err(Fail::Offline));
    }
    #[test]
    fn nothing_more_than_was_planned() {
        let p = whole();
        let but = |f: &dyn Fn(&mut Plan)| { let mut q = whole(); f(&mut q); q.is_within(&p) };
        assert!(but(&|_| {}) && but(&|q| q.aur.truncate(1)) && but(&|q| { q.repository.clear(); q.remove.clear(); }) && but(&|q| q.repository[0].why = For::Build) && but(&|q| q.repository[0].size = 0));
        // Another version, one that stays though it was to go, one more, another recipe or another package of one, and more that goes.
        assert!(!but(&|q| q.repository[0].item.version = "2-1".into()) && !but(&|q| q.repository[1].why = For::Needed) && !but(&|q| q.repository[0].item.name = "x".into()));
        assert!(!but(&|q| Arc::make_mut(&mut q.aur[0].recipe).files[0].bytes.push(b'x')) && !but(&|q| q.aur[0].packages.push(("more".into(), For::Build))) && !but(&|q| q.aur[1].packages[1].1 = For::Asked));
        assert!(!but(&|q| q.remove[0].name = "x".into()) && !but(&|q| q.mark[0].name = "x".into()) && !p.is_within(&Plan::default()) && Plan::default().is_within(&p));
    }
    #[test]
    fn what_root_has_to_do_first() {
        let p = whole();
        let of = |a: &Action| (a.mark.len(), a.want.iter().map(|(i, r)| format!("{} {r:?}", i.name)).collect::<Vec<_>>().join(", "), a.plan.len(), a.gone.len());
        assert_eq!(p.before().as_ref().map(of), Some((1, "lib Aside, gcc Aside".to_owned(), 2, 1)));
        let own = |asdeps| { let mut p = Plan { repository: whole().repository, asdeps, ..Default::default() }; p.repository[1].why = For::Asked; p.before().as_ref().map(of) };
        assert_eq!((own(false), own(true)), (Some((0, "lib Aside, gcc Own".into(), 2, 0)), Some((0, "lib Aside, gcc Other".into(), 2, 0))));
        // What's to be there instead of an installed one isn't cleared away again.
        let instead = |w: For, automatic, asdeps| Plan { asdeps, remove: vec![Gone { automatic, by: "lib".into(), ..whole().remove.remove(0) }], ..whole() }.reason("lib", w, &|n| n == "old");
        assert_eq!([instead(For::Needed, true, false), instead(For::Needed, false, false), instead(For::Build, false, false), instead(For::Asked, true, true)], [Reason::Own, Reason::Other, Reason::Aside, Reason::Other]);
        assert_eq!((p.reason("lib", For::Needed, &|_| true), Plan { remove: vec![Gone { automatic: true, by: "lib".into(), ..whole().remove.remove(0) }], ..whole() }.reason("lib", For::Needed, &|_| false)), (Reason::Aside, Reason::Other));
        assert!(Plan::default().before().is_none() && Plan { mark: p.mark, ..Default::default() }.before().is_some());
    }
    #[test]
    fn what_belongs_together() {
        let of = |new: &[Local], later: &[Local], have: &[Local]| together(&new.iter().collect::<Vec<_>>(), later, have).iter().zip(new).filter(|k| *k.0).map(|k| k.1.name.clone()).collect::<Vec<_>>().join(" ");
        let (app, data) = (|v: &str| l("app", v, &[], &[], &[&format!("data={v}")]), |v: &str| l("data", v, &[], &[], &[]));
        // The installed one still needs the older one, and its newer one is still to come.
        assert_eq!((of(&[data("2")], &[app("2")], &[app("1"), data("1")]), of(&[data("2"), app("2")], &[], &[app("1"), data("1")])), (String::new(), "data app".into()));
        // Nobody has the older one, or whoever has it doesn't get a newer one.
        assert_eq!((of(&[data("2")], &[app("2")], &[]), of(&[data("2")], &[], &[app("1"), data("1")])), ("data".into(), "data".into()));
        // It needs one that's still to come, and so does another one through it.
        assert_eq!(of(&[l("a", "1", &[], &[], &["b"]), l("on", "1", &[], &[], &["a"]), l("free", "1", &[], &[], &["zlib"])], &[l("b", "1", &[], &[], &["a"])], &[l("zlib", "1", &[], &[], &[])]), "free");
        // An older one of that will do as well.
        assert_eq!(of(&[l("a", "1", &[], &[], &["b"])], &[l("b", "2", &[], &[], &[])], &[l("b", "1", &[], &[], &[])]), "a");
    }
    #[test]
    fn what_is_installed_when() {
        let t = tempfile::tempdir().unwrap();
        let file = || fs::File::create(t.path().join("x")).unwrap();
        let built = |v: Local| Built { base: v.name.clone(), file: file(), size: 1, sum: String::new(), local: v, arch: "any".into(), date: 1, odd: vec![] };
        let part = |n: &str, more: &str, w: For| Part { recipe: made(&format!("pkgbase = {n}\n\tpkgver = 2\n\tpkgrel = 1\n\tarch = any\n{more}\n\npkgname = {n}\n"), "package() { :; }").into(), packages: vec![(n.into(), w)] };
        let mut p = Plan { aur: vec![part("tool", "", For::Build), part("data", "\tmakedepends = tool", For::Asked), part("lib", "", For::Needed), part("app", "\tdepends = data=2-1\n\tdepends = lib", For::Asked), part("more", "", For::Asked)], sandbox: true, ..Default::default() };
        let v = [built(l("tool", "2-1", &[], &[], &[])), built(l("data", "2-1", &[], &[], &[])), built(l("lib", "2-1", &[], &[], &[])), built(l("app", "2-1", &[], &[], &["data=2-1", "lib"])), built(l("more", "2-1", &[], &[], &[]))];
        let have = [l("data", "1-1", &[], &[], &[]), l("app", "1-1", &[], &[], &["data=1-1"])];
        let of = |p: &Plan, n: usize, v: &[Built], l: &[Local]| p.ready(n, v, l).iter().map(|b| b.local.name.clone()).collect::<Vec<_>>().join(" ");
        assert_eq!((0..5).map(|n| of(&p, n, &v[..=n], &have)).collect::<Vec<_>>(), ["", "", "", "data app lib", "data app more lib"]);
        // One of them couldn't be built, so the other one stays as it is.
        let v = [&v[1..3], &v[4..]].map(|v| v.iter().map(|b| built(b.local.clone())).collect::<Vec<_>>()).into_iter().flatten().collect::<Vec<_>>();
        assert_eq!(of(&p, 4, &v, &have), "more");
        // Nothing is shut in, so what's needed for building has to be there.
        p.sandbox = false;
        assert_eq!((of(&p, 0, &[built(l("tool", "2-1", &[], &[], &[]))], &have), of(&p, 4, &v, &[l("more", "2-1", &[], &[], &[])])), ("tool".into(), "data lib".into()));
        // Once more, whatever is there, but only what was asked for.
        p.rebuild = true;
        assert_eq!(of(&p, 4, &v, &[l("more", "3-1", &[], &[], &[]), l("data", "2-1", &[], &[], &[]), l("lib", "2-1", &[], &[], &[])]), "data more");
    }
}
