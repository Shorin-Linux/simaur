//! What's to be installed, from where, in which order and why.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::build::Built;
use crate::check::{Item, is_name, is_sum};
use crate::json::Json;
use crate::pacman::{self, Local, clean, is_against, is_need};
use crate::process::{Room, at, command};
use crate::recipe::{self, Ask, Found, Recipe, is_behind, is_commit};
use crate::root::{Action, Reason};
use crate::vaur::Verdict;
use crate::{Fail, Options, fresh};

/// As many recipes may belong to one plan.
const MANY: usize = 200;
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
pub struct Part { pub recipe: Recipe, pub packages: Vec<(String, For)> }
impl Part { pub(crate) fn names(&self) -> Vec<&str> { self.packages.iter().map(|p| p.0.as_str()).collect() } }
/// An installed one that goes, as it can't be there together with a new one.
#[derive(Clone, PartialEq, Debug)]
pub struct Gone { pub name: String, pub version: String, pub by: String }

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Plan {
    /** All that was asked for. */ pub names: Vec<String>,
    /** Those of them there's nothing to install for. */ pub current: Vec<Item>, /** Of these, those that are only there for others so far. They're marked as the user's own. */ pub mark: Vec<Item>,
    pub repository: Vec<Package>, /** Each before those that need it. */ pub aur: Vec<Part>, pub remove: Vec<Gone>,
    /** It's built in a sandbox. Then nothing from the AUR that's only for building is installed. */ pub sandbox: bool,
    /** What was asked for is only there for others if it's new, and stays what it was if it isn't. Otherwise it's marked as the user's own. */ pub asdeps: bool,
}

fn serves(parts: &[Part], dep: &str) -> bool { parts.iter().any(|p| p.packages.iter().any(|n| p.recipe.info.serves(&n.0, dep))) }
/// What these need to be built and to run that isn't there and that none of them is, each with who needs it.
fn needs(parts: &[Part], l: &[Local]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = vec![];
    for p in parts { for d in p.recipe.info.needs(&p.names()) { if !v.iter().any(|o| o.0 == d) && !l.iter().any(|l| l.serves(&d)) && !serves(parts, &d) { v.push((d, p.recipe.base.clone())); } } }
    // Recipes don't name what they expect everybody to have.
    if !parts.is_empty() && !l.iter().any(|l| l.serves("base-devel")) { v.push(("base-devel".into(), parts[0].recipe.base.clone())); }
    v
}
fn take(parts: &mut Vec<Part>, r: Option<Recipe>, base: &str, name: &str) -> bool {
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

/// `renew` are those that are known to be newer than what's installed.
pub fn make(names: &[String], renew: &[String], o: &Options, stop: &AtomicBool) -> Result<Plan, Fail> {
    // As long as pacman has no list of a repository, what's in there is only missing to us.
    worked_out(names, renew, o, stop).map_err(|f| if matches!(f, Fail::Missing(_) | Fail::Needs { .. }) && !pacman::has_lists() { Fail::Outdated(vec![]) } else { f })
}
fn worked_out(names: &[String], renew: &[String], o: &Options, stop: &AtomicBool) -> Result<Plan, Fail> {
    let room = Room::new(&o.cache)?;
    let ask = Ask { o, room: &room, stop };
    let l = pacman::locals();
    let mut own: Vec<String> = vec![];
    for n in names { if !own.contains(n) { own.push(n.clone()); } }
    let mut p = Plan { names: own.clone(), sandbox: o.sandbox, asdeps: o.asdeps || !renew.is_empty(), ..Default::default() };
    let (mut far, mut asked, mut targets, mut missing): (Vec<Found>, Vec<String>, Vec<String>, Vec<String>) = (vec![], vec![], vec![], own.iter().filter(|n| !is_name(n)).map(|n| clean(n)).collect());
    let some = pacman::serve(&own.iter().filter(|n| is_name(n)).cloned().collect::<Vec<_>>())?.0;
    let there = pacman::there(&some)?;
    let mut rest: Vec<String> = own.iter().filter(|n| is_name(n) && !there.contains(n)).cloned().collect();
    let groups = pacman::groups(&rest.iter().filter(|n| some.contains(n)).cloned().collect::<Vec<_>>());
    rest.retain(|n| !groups.iter().any(|g| g.0 == *n));
    let have = |n: &str| l.iter().find(|l| l.name == n);
    let as_it_is = |l: &Local| Item { repo: "local".into(), name: l.name.clone(), version: l.version.clone() };
    for n in there.into_iter().chain(groups.into_iter().map(|g| g.1)) { match have(&n) { Some(l) => p.current.push(as_it_is(l)), None => targets.push(n) } }
    let mut found = ask.look(&rest.iter().map(|n| (n.clone(), n.clone())).collect::<Vec<_>>())?;
    let mut old = vec![];
    for n in rest {
        match (found.remove(&n), have(&n)) {
            (Some(f), Some(l)) if !renew.contains(&n) && !is_behind(&l.version, &f.version) => old.push((l, f)),
            (Some(f), _) => far.push(f),
            (None, Some(l)) => p.current.push(as_it_is(l)),
            (None, None) => asked.push(n),
        }
    }
    for ((l, f), new) in old.iter().zip(fresh::moved(&old, &ask)?) { if new { far.push(f.clone()) } else { p.current.push(as_it_is(l)) } }
    // Something in a repository may stand for it, as with pacman, if nothing that's there does.
    asked.retain(|n| { let l = l.iter().find(|l| l.serves(n)); p.current.extend(l.map(as_it_is)); l.is_none() });
    let (others, none): (Vec<_>, Vec<_>) = asked.into_iter().partition(|n| some.contains(n));
    missing.extend(none);
    if !missing.is_empty() { return Err(Fail::Missing(missing)); }
    targets.extend(others.iter().cloned());
    let asked: Vec<String> = far.iter().map(|f| f.name.clone()).collect();
    let is_own = |f: &pacman::Far| targets.contains(&f.item.name) || others.iter().any(|d| f.local.serves(d));

    let first = pacman::plan(&targets)?;
    let base: Vec<Local> = l.iter().cloned().chain(first.iter().map(|f| f.local.clone())).collect();
    fetch(&mut p.aur, &far, &ask)?;
    let mut served: Vec<String> = vec![];
    loop {
        if stop.load(Relaxed) { return Err(Fail::Stopped); }
        let lacks: Vec<(String, String)> = needs(&p.aur, &base).into_iter().filter(|d| !served.contains(&d.0)).collect();
        // Another package of a recipe that's here already.
        let beside: Vec<(String, String)> = lacks.iter().filter_map(|(d, _)| p.aur.iter().find_map(|p| Some((p.recipe.base.clone(), p.recipe.info.packages().find(|n| p.recipe.info.serves(n, d))?.to_owned())))).collect();
        if beside.iter().fold(false, |more, (b, n)| take(&mut p.aur, None, b, n) || more) { continue; }
        let by = |d: &str| lacks.iter().find(|l| l.0 == d).map_or_else(String::new, |l| l.1.clone());
        // What can't be a package's name won't be found anywhere, and nobody is asked for it.
        if let Some((d, by)) = lacks.iter().find(|d| !is_need(&d.0)) { return Err(Fail::Needs { what: clean(d), by: by.clone() }); }
        let (some, rest) = pacman::serve(&lacks.iter().map(|d| d.0.clone()).collect::<Vec<_>>())?;
        served.extend(some);
        if rest.is_empty() { break; }
        let mut new = vec![];
        for (d, f) in rest.iter().zip(ask.find(&rest)?) { new.push(f.ok_or_else(|| Fail::Needs { what: d.clone(), by: by(d) })?); }
        // What its .SRCINFO says isn't what the server says.
        if !fetch(&mut p.aur, &new, &ask)? { return Err(Fail::Needs { by: by(&rest[0]), what: rest[0].clone() }); }
    }
    if let Some((n, _)) = p.aur.iter().flat_map(|p| p.packages.iter().filter(|n| !p.recipe.info.fits_here(&n.0))).next() { return Err(Fail::Arch(n.clone())); }
    p.aur = in_order(std::mem::take(&mut p.aur))?;
    mark(&mut p.aur, &asked, &base);

    let with = |more: &[String]| pacman::plan(&targets.iter().chain(more).cloned().collect::<Vec<_>>());
    let run: Vec<String> = running(&p.aur, &base).into_iter().filter(|d| served.contains(d)).collect();
    let run = if run.is_empty() { first } else { with(&run)? };
    let all = if served.iter().all(|d| run.iter().any(|f| f.local.serves(d))) { run.clone() } else { with(&served)? };
    p.repository = all.iter().map(|f| Package { item: f.item.clone(), size: f.size, why: if is_own(f) { For::Asked } else if run.iter().any(|r| r.item.name == f.item.name) { For::Needed } else { For::Build } }).collect();
    let half: Vec<String> = all.iter().filter(|f| have(&f.item.name).is_some_and(|l| l.version != f.item.version)).map(|f| f.item.name.clone()).collect();
    if !half.is_empty() { return Err(Fail::Outdated(half)); }
    let new: Vec<Local> = all.into_iter().map(|f| f.local).chain(p.aur.iter().flat_map(|p| p.packages.iter().filter(|n| !o.sandbox || n.1 != For::Build).map(|n| p.recipe.info.as_local(&n.0)))).collect();
    for (n, a) in new.iter().enumerate() { if let Some(b) = new[n + 1..].iter().find(|b| is_against(a, b)) { return Err(Fail::Conflict(a.name.clone(), b.name.clone())); } }
    let gone = pacman::conflicts(&new, &l);
    // One that was asked for as well doesn't go for another.
    if let Some((l, by)) = gone.iter().find(|g| p.current.iter().any(|c| c.name == g.0.name)) { return Err(Fail::Conflict(by.clone(), l.name.clone())); }
    let broken = pacman::broken(&new, &gone.iter().map(|g| g.0.clone()).collect::<Vec<_>>(), &l);
    if !broken.is_empty() { return Err(Fail::Breaks(broken)); }
    p.remove = gone.into_iter().map(|(l, by)| Gone { name: l.name, version: l.version, by }).collect();
    if !p.asdeps { p.mark = p.current.iter().filter(|c| l.iter().any(|l| l.name == c.name && pacman::is_for_others(l))).cloned().collect(); }
    Ok(p)
}
/// Whether any of these is something new.
fn fetch(parts: &mut Vec<Part>, v: &[Found], ask: &Ask) -> Result<bool, Fail> {
    let mut new: Vec<Found> = vec![];
    for f in v { if !new.iter().any(|n| n.base == f.base) && !parts.iter().any(|p| p.recipe.base == f.base) { new.push(f.clone()); } }
    if parts.len() + new.len() > MANY { return Err(Fail::Other(format!("> {MANY}"))); }
    let mut got = ask.fetch(&new)?;
    let mut more = false;
    for f in v { let r = got.iter().position(|r| r.base == f.base).map(|i| got.swap_remove(i)); more |= take(parts, r, &f.base, &f.name); }
    Ok(more)
}

impl Plan {
    /// Whether all of it is there already.
    pub fn is_done(&self) -> bool {
        let l = pacman::locals();
        let has = |n: &str| l.iter().find(|l| l.name == n && (self.asdeps || !pacman::is_for_others(l)));
        self.mark.iter().all(|m| has(&m.name).is_some()) && self.repository.iter().filter(|p| p.why == For::Asked).all(|p| has(&p.item.name).is_some())
            && self.aur.iter().all(|p| p.packages.iter().filter(|n| n.1 == For::Asked).all(|n| has(&n.0).is_some_and(|l| !p.recipe.is_moving() && !is_behind(&l.version, &p.recipe.info.version))))
    }
    /// How much there is to download from pacman's repositories.
    pub fn download(&self) -> u64 { self.repository.iter().map(|p| p.size).sum() }
    fn reason(&self, w: For) -> Reason { match w { For::Asked if self.asdeps => Reason::Other, For::Asked => Reason::Own, _ => Reason::Aside } }
    /// What has to be run as root before anything is built, if there's something: installs what's from pacman's repositories, and marks what's there already.
    pub fn before(&self) -> Option<Action<'_>> {
        let a = Action { mark: self.mark.clone(), want: self.repository.iter().map(|p| (p.item.clone(), self.reason(p.why))).collect(), files: vec![], plan: self.repository.iter().map(|p| p.item.clone()).collect(), gone: self.remove.clone() };
        (!a.want.is_empty() || !a.mark.is_empty()).then_some(a)
    }
    /// What has to be run as root once the packages of this part are built. That's nothing if it has none that stay, if they're there already, or if they can't be there before a later part is.
    pub fn after<'a>(&self, n: usize, built: &'a [Built]) -> Option<Action<'a>> {
        let l = pacman::locals();
        let before = if n == 0 { vec![] } else { self.ready(n - 1, built, &l) };
        let files: Vec<&Built> = self.ready(n, built, &l).into_iter().filter(|b| !before.iter().any(|o| std::ptr::eq(*o, *b))).collect();
        let want: Vec<(Item, Reason)> = files.iter().map(|b| (Item { repo: "local".into(), name: b.local.name.clone(), version: b.local.version.clone() }, self.reason(self.why(b)))).collect();
        (!files.is_empty()).then(|| Action { mark: vec![], plan: want.iter().map(|w| w.0.clone()).collect(), want, files, gone: self.remove.clone() })
    }
    /// Of the packages of the parts up to this one those that can be installed by then and aren't yet.
    fn ready<'a>(&self, n: usize, built: &'a [Built], l: &[Local]) -> Vec<&'a Built> {
        let built: Vec<&Built> = built.iter().filter(|b| self.aur[..=n].iter().any(|p| p.recipe.base == b.base)).collect();
        let mut now: Vec<&Built> = built.iter().filter(|b| !self.sandbox || self.why(b) == For::Asked).copied().collect();
        // What those need to run and was built as well comes along.
        let mut i = 0;
        while i < now.len() { for b in &built { if !now.iter().any(|n| std::ptr::eq(*n, *b)) && now[i].local.depends.iter().any(|d| b.local.serves(d)) { now.push(b); } } i += 1; }
        // Nothing goes back to an older version.
        now.retain(|b| l.iter().find(|l| l.name == b.local.name).is_none_or(|l| is_behind(&l.version, &b.local.version)));
        // What isn't there yet, whether it's still to be built or couldn't be.
        let later: Vec<Local> = self.aur.iter().flat_map(|p| p.packages.iter().filter(|q| !built.iter().any(|b| b.local.name == q.0)).map(|q| p.recipe.info.as_local(&q.0))).collect();
        let keep = together(&now.iter().map(|b| &b.local).collect::<Vec<_>>(), &later, l);
        now.into_iter().zip(keep).filter(|b| b.1).map(|b| b.0).collect()
    }

    fn list(&self) -> Json {
        let of = |i: &Item| [("name", (&i.name).into()), ("version", (&i.version).into())];
        let own = |v: &[String]| Json::List(v.iter().map(Json::from).collect());
        [
            ("format", FORMAT.into()), ("sandbox", self.sandbox.into()), ("asdeps", self.asdeps.into()), ("names", own(&self.names)), ("current", self.current.iter().map(|i| of(i).into()).collect::<Vec<_>>().into()), ("mark", self.mark.iter().map(|i| of(i).into()).collect::<Vec<_>>().into()),
            ("repository", self.repository.iter().map(|p| { let [n, v] = of(&p.item); [("repo", (&p.item.repo).into()), n, v, ("size", p.size.into()), ("for", p.why.name().into())].into() }).collect::<Vec<_>>().into()),
            ("aur", self.aur.iter().map(|p| {
                let r = &p.recipe;
                let (verdict, danger, why) = match &r.verdict { Verdict::Safe => ("safe", 0, ""), Verdict::Unsafe { danger, why } => ("unsafe", *danger, why.as_str()), Verdict::New => ("new", 0, ""), Verdict::Unknown => ("unknown", 0, "") };
                [("base", (&r.base).into()), ("version", (&r.info.version).into()), ("moving", r.is_moving().into()), ("url", (&r.url).into()), ("commit", (&r.commit).into()), ("verdict", verdict.into()), ("danger", u64::from(danger).into()), ("reason", why.into()),
                    ("packages", p.packages.iter().map(|n| [("name", (&n.0).into()), ("for", n.1.name().into())].into()).collect::<Vec<_>>().into()),
                    ("files", r.files.iter().map(|f| [("path", (&f.path).into()), ("size", (f.bytes.len() as u64).into()), ("runs", f.runs.into())].into()).collect::<Vec<_>>().into())].into()
            }).collect::<Vec<_>>().into()),
            ("remove", self.remove.iter().map(|g| [("name", (&g.name).into()), ("version", (&g.version).into()), ("by", (&g.by).into())].into()).collect::<Vec<_>>().into()),
        ].into()
    }
    /// Stands for all of it, with every byte of every file.
    pub fn id(&self) -> Result<String, Fail> { let list = self.list().write(); sum(std::iter::once(list.as_bytes()).chain(self.aur.iter().flat_map(|p| p.recipe.files.iter().map(|f| f.bytes.as_slice())))) }
    /// All of it but what's in the files, for other programs.
    pub fn json(&self) -> Result<Json, Fail> { let Json::Map(mut m) = self.list() else { return Err(Fail::Changed) }; m.insert(1, ("id".into(), (&self.id()?).into())); m.insert(2, ("download".into(), self.download().into())); Ok(Json::Map(m)) }
    /// Puts all of it into a folder that's new or empty: each recipe in one called like it, and `plan.json`.
    pub fn save(&self, d: &Path) -> Result<(), Fail> {
        fs::create_dir_all(d).map_err(|e| at(d, e))?;
        if fs::read_dir(d)?.next().is_some() { return Err(std::io::Error::from_raw_os_error(libc::ENOTEMPTY).into()); }
        for p in &self.aur { fs::create_dir(d.join(&p.recipe.base))?; p.recipe.write(&d.join(&p.recipe.base))?; }
        Ok(fs::write(d.join(LIST), self.json()?.write() + "\n")?)
    }
    /// Reads it back, if it's still just what was saved. With `id` it also has to be that one.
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
            sandbox: j.is("sandbox"), asdeps: j.is("asdeps"),
            mark: j.list("mark").iter().map(|c| item(c, "local")).collect::<Option<_>>()?,
            names: j.list("names").iter().map(|n| if let Json::Text(n) = n { is_name(n).then(|| n.clone()) } else { None }).collect::<Option<_>>()?,
            current: j.list("current").iter().map(|c| item(c, "local")).collect::<Option<_>>()?,
            repository: j.list("repository").iter().map(|p| Some(Package { item: item(p, p.text("repo")?)?, size: p.number("size")? as u64, why: For::read(p)? })).collect::<Option<_>>()?,
            aur: j.list("aur").iter().map(|p| {
                let (base, commit) = (p.text("base").filter(|b| is_name(b))?, p.text("commit").filter(|c| is_commit(c))?);
                let verdict = match p.text("verdict")? { "safe" => Verdict::Safe, "unsafe" => Verdict::Unsafe { danger: p.number("danger")? as u8, why: p.text("reason")?.into() }, "new" => Verdict::New, _ => Verdict::Unknown };
                let recipe = Recipe::new(recipe::read(&d.join(base))?, p.text("url")?.into(), commit.into(), verdict).filter(|r| r.base == base)?;
                let packages = p.list("packages").iter().map(|n| Some((recipe.info.packages().find(|o| n.text("name") == Some(o))?.to_owned(), For::read(n)?))).collect::<Option<_>>()?;
                Some(Part { recipe, packages })
            }).collect::<Option<_>>()?,
            remove: j.list("remove").iter().map(|g| { let i = item(g, "local")?; Some(Gone { name: i.name, version: i.version, by: g.text("by")?.into() }) }).collect::<Option<_>>()?,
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
    use crate::recipe::tests::{made, recipe};
    pub fn part(name: &str, more: &str) -> Part { Part { recipe: recipe(name, more), packages: vec![(name.into(), For::Build)] } }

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
    fn what_is_not_there() {
        let v = [part("a", "\tdepends = b\n\tmakedepends = cmake\n\tdepends = gone>1"), part("b", "\tdepends = cmake")];
        let of = |v: &[Part], l: &[Local]| needs(v, l).into_iter().map(|n| format!("{} {}", n.0, n.1)).collect::<Vec<_>>().join(", ");
        assert_eq!(of(&v, &[l("gone", "1", &[], &[], &[])]), "gone>1 a, cmake a, base-devel a");
        assert_eq!((of(&v, &[l("x", "1", &[], &["gone=2", "cmake"], &[]), l("base-devel", "1", &[], &[], &[])]), of(&[], &[])), (String::new(), String::new()));
    }
    fn whole() -> Plan {
        let item = |r: &str, n: &str| Item { repo: r.into(), name: n.into(), version: "1-1".into() };
        let mut two = Part { recipe: made("pkgbase = two\n\tpkgver = 1\n\tpkgrel = 1\n\tarch = any\n\npkgname = two\n\tdepends = lib\n\npkgname = two-more\n", "package_two() { :; }\n"), packages: vec![("two".into(), For::Asked), ("two-more".into(), For::Needed)] };
        two.recipe.verdict = Verdict::Unsafe { danger: 8, why: "it \"does\"\nthings".into() };
        two.recipe.files.push(recipe::File { path: "keys/pgp/a.asc".into(), bytes: vec![0, 255], runs: true });
        two.recipe.files.sort_by(|a, b| a.path.cmp(&b.path));
        Plan { names: vec!["two".into(), "gtk3".into()], current: vec![item("local", "gtk3")], mark: vec![item("local", "gtk3")], asdeps: false, repository: vec![Package { item: item("extra", "lib"), size: 7, why: For::Needed }, Package { item: item("core", "gcc"), size: 9, why: For::Build }], aur: vec![part("tool", ""), two], remove: vec![Gone { name: "old".into(), version: "0-1".into(), by: "two".into() }], sandbox: true }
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
        // Whatever is different, it isn't that one any more.
        let list = fs::read_to_string(d.join(LIST)).unwrap();
        let put = |f: &str, s: &[u8]| fs::write(d.join(f), s).unwrap();
        for (f, s) in [("two/PKGBUILD", b"package_two() { evil; }\n".as_slice()), ("two/keys/pgp/a.asc", &[0]), ("two/more", b""), ("tool/.SRCINFO", b"")] {
            let old = fs::read(d.join(f)).ok();
            put(f, s);
            assert_eq!(Plan::load(&d, None), Err(Fail::Changed), "{f}");
            match old { Some(o) => put(f, &o), None => fs::remove_file(d.join(f)).unwrap() }
        }
        for (a, b) in [("\"asked\"", "\"build\""), ("\"unsafe\"", "\"safe\""), ("\"lib\"", "\"evil\""), ("\"two-more\"", "\"x\""), ("\"base\":\"two\"", "\"base\":\"../two\""), ("\"format\":1", "\"format\":2"), ("{", "")] { assert!(list.contains(a)); put(LIST, list.replacen(a, b, 1).as_bytes()); assert_eq!(Plan::load(&d, None), Err(Fail::Changed), "{a}"); }
        put(LIST, list.as_bytes());
        assert!(Plan::load(&d, None).is_ok());
    }
    #[test]
    fn what_root_has_to_do_first() {
        let p = whole();
        let of = |a: &Action| (a.mark.len(), a.want.iter().map(|(i, r)| format!("{} {r:?}", i.name)).collect::<Vec<_>>().join(", "), a.plan.len(), a.gone.len());
        assert_eq!(p.before().as_ref().map(of), Some((1, "lib Aside, gcc Aside".to_owned(), 2, 1)));
        let own = |asdeps| { let mut p = Plan { repository: whole().repository, asdeps, ..Default::default() }; p.repository[1].why = For::Asked; p.before().as_ref().map(of) };
        assert_eq!((own(false), own(true)), (Some((0, "lib Aside, gcc Own".into(), 2, 0)), Some((0, "lib Aside, gcc Other".into(), 2, 0))));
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
        let built = |v: Local| Built { base: v.name.clone(), file: file(), size: 1, sum: String::new(), local: v, odd: vec![] };
        let part = |n: &str, more: &str, w: For| Part { recipe: made(&format!("pkgbase = {n}\n\tpkgver = 2\n\tpkgrel = 1\n\tarch = any\n{more}\n\npkgname = {n}\n"), "package() { :; }"), packages: vec![(n.into(), w)] };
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
    }
}
