//! From what it was told to how it ended.

mod args;
mod user;
mod words;

use std::fs::{self, File};
use std::io::{self, IsTerminal, Write};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use simaur::{Built, Fail, For, Item, Json, MANY, Options, Part, Plan, Root, Shelf, Step, Updates, Verdict, Why};

use args::{Args, What};
use user::User;
use words::{code, failed, tr};

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: i32) { STOP.store(true, Relaxed); }

const USAGE: u8 = 2;
const REFUSED: u8 = 3;
/// Something has to be installed before the rest can be built.
const WAITS: u8 = 17;
const STOPPED: u8 = 130;
/// What `build` ends with, for whoever looks later.
const RESULT: &str = "packages.json";
/// No end at all: something has changed meanwhile, and it has to be planned anew.
const AGAIN: u8 = 255;
/// After these nothing else is tried: nobody agreed, or it'd be the same again.
const ENDS: [u8; 6] = [REFUSED, 9, 10, 11, 14, STOPPED];
/// As many logs are kept.
const LOGS: usize = 10;

/// Whether stdout is for another program, and all that's for people goes to stderr.
static ASIDE: AtomicBool = AtomicBool::new(false);
fn is_aside() -> bool { ASIDE.load(Relaxed) }
/// How it's said: with a tag, and what's gone wrong apart from the rest.
fn say(tag: (&str, &str), colour: &str, err: bool, s: &str) {
    let (t, err) = (if words::chinese() { tag.0 } else { tag.1 }, err || is_aside());
    let is = if err { io::stderr().is_terminal() } else { io::stdout().is_terminal() };
    let l = if is { format!("\x1b[1;{colour}m[{t}]\x1b[0m {s}\n") } else { format!("[{t}] {s}\n") };
    // Whoever listened may be gone, which is no reason to stop half way.
    if err { io::stderr().write_all(l.as_bytes()).ok(); } else { io::stdout().write_all(l.as_bytes()).ok(); }
}
fn note(s: &str) { say(("消息", "info"), "34", false, s); }
fn done(s: &str) { say(("成功", "done"), "32", false, s); }
fn warn(s: &str) { say(("注意", "note"), "33", true, s); }
fn wrong(s: &str) { say(("错误", "error"), "31", true, s); }
fn put(s: &str) { if is_aside() { io::stderr().write_all(s.as_bytes()).ok(); } else { io::stdout().write_all(s.as_bytes()).and_then(|()| io::stdout().flush()).ok(); } }
fn colour() -> bool { if is_aside() { io::stderr().is_terminal() } else { io::stdout().is_terminal() } }
/// For another program: one line, and the only one it gets.
fn tell(j: &Json) { io::stdout().write_all((j.write() + "\n").as_bytes()).and_then(|()| io::stdout().flush()).ok(); }

/// Why it ends, as a number, once that has been said. For other programs it's more than that, unless they know already.
struct Over(u8, Option<Json>);
impl Over { fn of(f: &Fail) -> Over { Over(code(f), Some(f.json())) } }
impl From<Fail> for Over { fn from(f: Fail) -> Self { wrong(&failed(&f)); Over::of(&f) } }
fn usage(s: &str) -> Over { wrong(s); Over(USAGE, Some(words::error("usage", &[s]))) }

/// What has become of it.
#[derive(Default)]
struct Did { installed: Vec<(Item, For, Option<&'static str>)>, current: Vec<String>, unchecked: Vec<String>, marked: Vec<String>, removed: Vec<Item>, left: Vec<(String, Fail)>, failed: Vec<(String, Fail)>, /** What `build` was called for. */ builds: bool, /** What has to be there first. */ lacks: Vec<String>, packages: Vec<Json>, /** What goes for these. */ removes: Vec<Json> }
impl Did {
    fn json(&self, log: Option<&Path>, error: Option<Json>) -> Json {
        let of = |i: &Item| [("name", (&i.name).into()), ("version", (&i.version).into())];
        let names = |v: &[String]| Json::from(v.iter().map(Json::from).collect::<Vec<_>>());
        let why = |v: &[(String, Fail)]| Json::from(v.iter().map(|(n, f)| [("name", n.into()), ("error", f.json())].into()).collect::<Vec<_>>());
        let end = |log: Option<&Path>, error: Option<Json>| [("left", why(&self.left)), ("failed", why(&self.failed)), ("log", log.map_or(Json::Null, |p| (&*p.to_string_lossy()).into())), ("error", error.unwrap_or(Json::Null))];
        if self.builds {
            let all = [("format", 1u64.into()), ("lacks", names(&self.lacks)), ("packages", self.packages.clone().into()), ("remove", self.removes.clone().into()), ("current", names(&self.current)), ("unchecked", names(&self.unchecked))];
            return Json::Map(all.into_iter().chain(end(log, error)).map(|(k, v)| (k.to_owned(), v)).collect());
        }
        let all = [
            ("format", 1u64.into()), ("installed", self.installed.iter().map(|(i, w, verdict)| { let m: Vec<(String, Json)> = of(i).into_iter().chain([("for", w.name().into())]).chain(verdict.map(|v| ("verdict", v.into()))).map(|(k, v)| (k.to_owned(), v)).collect(); Json::Map(m) }).collect::<Vec<_>>().into()), ("current", names(&self.current)), ("unchecked", names(&self.unchecked)), ("marked", names(&self.marked)),
            ("removed", self.removed.iter().map(|i| of(i).into()).collect::<Vec<_>>().into()),
        ];
        Json::Map(all.into_iter().chain(end(log, error)).map(|(k, v)| (k.to_owned(), v)).collect())
    }
}

pub fn main() -> u8 {
    let given: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    // Whoever wants JSON gets some, even if the rest of it makes no sense.
    let json = given.iter().take_while(|a| *a != "--").any(|a| a == "--json");
    let a = match args::read(given.into_iter()) {
        Ok(a) => a,
        Err(e) => {
            let Over(n, why) = usage(&e);
            eprint!("{}", tr!("请运行 simaur --help 查看用法。\n", "Run simaur --help for the usage.\n"));
            if json { tell(&words::json(why.unwrap_or(Json::Null))); }
            return n;
        }
    };
    match a.what {
        What::Help => { put(&words::help()); return 0; }
        What::Version => { put(concat!("simaur ", env!("CARGO_PKG_VERSION"), "\n")); return 0; }
        What::AsRoot => return u8::from(!simaur::serve()),
        _ => {}
    }
    // SAFETY: the handler only sets a flag. Whatever waits is woken, and looks at it.
    unsafe {
        let mut s: libc::sigaction = std::mem::zeroed();
        s.sa_sigaction = stop as *const () as usize;
        for n in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] { libc::sigaction(n, &s, std::ptr::null_mut()); }
    }
    let builds = a.what == What::Build;
    let does = builds || matches!(a.what, What::Install | What::Update);
    ASIDE.store(json && does, Relaxed);
    let (r, did) = match Run::new(a) {
        Ok(mut r) => { let mut end = r.go(); if let Err(e) = r.note_down(&end) && end.is_ok() { end = Err(e); } let log = r.logged().map(Path::to_owned); (end, (std::mem::take(&mut r.did), log)) }
        Err(e) => (Err(e), (Did { builds, ..Did::default() }, None)),
    };
    let (n, why) = match r { Ok(()) => (0, None), Err(Over(n, why)) => (n, why) };
    if json && does { tell(&did.0.json(did.1.as_deref(), why)); } else if json && let Some(why) = why { tell(&words::json(why)); }
    n
}

struct Run { did: Did, /** Where what's built went. */ shelf: Option<Shelf>, a: Args, o: Options, user: Option<User>, /** This program itself. */ me: PathBuf, log: Option<(PathBuf, File)> }
impl Run {
    fn new(mut a: Args) -> Result<Run, Over> {
        let me = std::env::current_exe().map_err(Fail::from)?;
        let root = user::is_root();
        if a.user.is_some() && !root { return Err(usage(&tr!("只有以 root 身份运行时才能使用 --user。", "--user is only for root."))); }
        if let Some(n) = a.user.as_ref().filter(|n| user::ordinary(n).is_none()) { return Err(usage(&tr!("用户 {n} 不存在，或者是 root。", "there's no user {n}, or it's root."))); }
        // Whoever builds has nothing there that stays.
        if a.keep_sources && root { return Err(usage(&tr!("以 root 身份运行时不能使用 --keep-sources。", "--keep-sources isn't for root."))); }
        let var = |k| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
        let cache = if root { "/var/cache/simaur".into() } else { var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache"))).ok_or_else(|| usage(&tr!("未设置 HOME。", "HOME isn't set.")))?.join("simaur") };
        let log = if a.quiet { Some(log(&cache)?) } else { None };
        let user = if root { Some(User::new(a.user.as_deref()).map_err(|e| Over::from(Fail::Other(e)))?) } else { None };
        let builds = a.what == What::Build;
        // Only what's in the AUR is built.
        if builds { for n in &mut a.names { if !n.starts_with("aur/") { n.insert_str(0, "aur/"); } } }
        // Where root's builds work goes at the end, but this stays.
        let notes = cache.join("made");
        let mut o = Options::new(user.as_ref().and_then(|u| Some(u.room.as_ref()?.path().to_owned())).unwrap_or(cache));
        (o.asdeps, o.partial, o.history, o.rebuild, o.prefer) = (a.asdeps, a.partial, a.history, a.rebuild, a.prefer.clone());
        (o.vaur, o.keep_sources, o.notes) = (!a.no_vaur, a.keep_sources, notes);
        // Whoever isn't asked has to have said it before.
        o.keeps = a.yes && !a.replace;
        if let Some(u) = &a.aur { o.aur = u.clone(); }
        if let Some(p) = &a.conf { o.settings(p, &STOP).map_err(|f| if f == Fail::Stopped { f.into() } else { usage(&tr!("无法读取 {}，或者它的内容无效。", "{} can't be read, or it isn't valid.", p.display())) })?; }
        Ok(Run { did: Did { builds, ..Did::default() }, shelf: None, a, o, user, me, log })
    }
    fn newer(&self) -> Result<Updates, Fail> {
        let u = simaur::updates(&self.o, &STOP)?;
        if self.user.is_some() { self.rooted(|| simaur::remember(&self.o)).ok(); }
        Ok(u)
    }
    fn go(&mut self) -> Result<(), Over> {
        match self.a.what {
            What::Plan | What::Fetch => {
                self.shut_in()?;
                self.is_free()?;
                let p = simaur::plan(&self.a.names, &self.o, &STOP)?;
                if let Some(d) = &self.a.dir { self.rooted(|| p.save(d))?; }
                if self.a.json { tell(&p.json()?); } else { put(&words::plan(&p, colour())); self.warn_about(&p); if let Some(d) = &self.a.dir { done(&tr!("已保存到 {}", "saved to {}", d.display())); } }
                match p.left.first() { Some((_, why)) if p.names.is_empty() => Err(Over(code(why), None)), _ => Ok(()) }
            }
            What::Updates => {
                let u = self.newer()?;
                if self.a.json { tell(&u.json()); } else { self.show(&u); }
                Ok(())
            }
            What::Update => {
                self.shut_in()?;
                let u = self.newer()?;
                self.show(&u);
                self.did.unchecked.clone_from(&u.unchecked);
                let mut rest: Vec<(&str, &str)> = u.list.iter().filter(|u| !u.ignored).map(|u| (u.name.as_str(), u.old.as_str())).collect();
                let (mut many, mut end) = (MANY, Ok(()));
                // As many of them at once as one plan can hold with all they need.
                while !rest.is_empty() {
                    let now = rest.len().min(many);
                    let mut p = match u.plan(&rest[..now].iter().map(|n| n.0.to_owned()).collect::<Vec<_>>(), &self.o, &STOP) {
                        Ok(p) => p,
                        Err(Fail::Many) if now > 1 => { many = now / 2; continue; }
                        // It needs more than that on its own.
                        Err(Fail::Many) => { self.did.left.push((rest.remove(0).0.to_owned(), Fail::Many)); continue; }
                        Err(f) => { end = Err(f.into()); break; }
                    };
                    rest.drain(..now);
                    let r = self.partly(&mut p);
                    self.did.left.append(&mut p.left);
                    if let Err(Over(n, _)) = &r && ENDS.contains(n) { return r; }
                    end = end.and(r);
                    // Another one may have needed some of these.
                    let has = simaur::locals();
                    let is_old = |n: &str, old: &str| has.iter().any(|l| l.name == n && l.version == old);
                    rest.retain(|n| is_old(n.0, n.1));
                    self.did.left.retain(|l| u.list.iter().any(|u| u.name == l.0 && is_old(&u.name, &u.old)));
                }
                self.say_left(end)
            }
            _ => {
                self.shut_in()?;
                let mut p = match self.a.dir.clone() { Some(d) => self.skipped(self.rooted(|| Plan::load(&d, self.a.id.as_deref()))?)?, None => simaur::plan(&self.a.names, &self.o, &STOP)? };
                if self.did.builds && self.a.dir.is_some() && !p.is_still() { return Err(Fail::Changed.into()); }
                if !p.aur.is_empty() && p.sandbox && !self.o.sandbox { return Err(Fail::Sandbox.into()); }
                if !p.aur.is_empty() && self.a.sandbox && !p.sandbox { wrong(&tr!("安装计划不使用沙盒，请重新运行 simaur fetch。", "this was planned without a sandbox. Run simaur fetch again.")); return Err(Over::of(&Fail::Sandbox)); }
                // What was saved was planned without anybody being asked. Once it's all there, nothing goes any more.
                if self.o.keeps && self.a.dir.is_some() && let Some(why) = p.unasked() && !p.is_done() { return Err(why.into()); }
                let mut r = if self.a.partial { self.partly(&mut p) } else { self.go_on(&p) };
                while matches!(r, Err(Over(AGAIN, _))) {
                    p = simaur::plan(&self.a.names, &self.o, &STOP)?;
                    r = if self.a.partial { self.partly(&mut p) } else { self.go_on(&p) };
                }
                if self.a.partial { self.did.left = p.left; }
                if let Err(Over(n, _)) = &r && ENDS.contains(n) { return r; }
                self.say_left(r)
            }
        }
    }
    /// Without those nobody wants after all.
    fn skipped(&self, p: Plan) -> Result<Plan, Fail> {
        if self.a.skip.is_empty() { return Ok(p); }
        let of = |n: &String| part(&p, n).map(|i| p.aur[i].recipe.base.as_str());
        let none: Vec<String> = self.a.skip.iter().filter(|n| of(n).is_none()).cloned().collect();
        if !none.is_empty() { return Err(Fail::Missing(none)); }
        let q = p.without(&self.a.skip.iter().filter_map(of).collect::<Vec<_>>(), &self.o, &STOP)?;
        let too: Vec<&str> = p.names.iter().filter(|n| !q.names.contains(n) && !self.a.skip.iter().any(|s| of(s) == of(n))).map(String::as_str).collect();
        if !too.is_empty() { warn(&tr!("以下软件包需要已跳过的软件包，因此也已跳过：{}", "also left out, as they need what was left out: {}", too.join(" "))); }
        Ok(q)
    }
    fn go_on(&mut self, p: &Plan) -> Result<(), Over> {
        for n in &p.unchecked { if !self.did.unchecked.contains(n) { self.did.unchecked.push(n.clone()); } }
        if self.did.builds && !p.aur.is_empty() && !(self.a.dir.is_some() && p.is_done()) { return self.make(p); }
        let is_done = self.did.builds || if self.a.dir.is_some() { p.is_done() } else { p.repository.is_empty() && p.aur.is_empty() && p.mark.is_empty() };
        if !is_done { if self.a.dir.is_some() && !p.is_still() { return Err(Fail::Changed.into()); } return self.install(p); }
        if !p.unchecked.is_empty() { warn(&words::unchecked(&p.unchecked)); }
        // What was planned before may be there by now, which is as good.
        self.did.current.extend(p.current.iter().map(|i| &i.name).chain(p.repository.iter().filter(|q| q.why == For::Asked).map(|q| &q.item.name)).chain(p.aur.iter().flat_map(|a| &a.packages).filter(|n| n.1 == For::Asked).map(|n| &n.0)).cloned());
        let same = if p.current.is_empty() { p.names.join(" ") } else { words::current(p) };
        if p.names.is_empty() { note(&tr!("没有需要安装的软件包。", "there's nothing to install.")); } else if !same.is_empty() { note(&tr!("已安装，无需更新：{same}", "installed and up to date: {same}")); }
        Ok(())
    }
    /// Installs what can be of it. What can't comes to those that are left out.
    fn partly(&mut self, p: &mut Plan) -> Result<(), Over> {
        for a in self.refused(&p.clone()) {
            if !p.aur.iter().any(|b| b.recipe.base == a.recipe.base) { continue; }
            let q = p.without(&[&a.recipe.base], &self.o, &STOP)?;
            let gone: Vec<_> = p.names.iter().filter(|n| !q.names.contains(n)).map(|n| (n.clone(), Fail::Unsafe(vec![a.packages[0].0.clone()]))).collect();
            *p = q;
            p.left.extend(gone);
        }
        if p.names.is_empty() { Ok(()) } else { self.go_on(p) }
    }
    /// Says what was left out, which it ends with if nothing else went wrong.
    fn say_left(&self, end: Result<(), Over>) -> Result<(), Over> {
        for (n, why) in &self.did.left { wrong(&tr!("已跳过 {n}：{}", "left out {n}: {}", failed(why))); }
        end?;
        self.did.left.first().map_or(Ok(()), |(_, why)| Err(Over::of(why)))
    }
    /// Where all that pacman and makepkg said is, if it's anything.
    fn logged(&self) -> Option<&Path> { self.log.as_ref().filter(|(_, f)| f.metadata().is_ok_and(|m| m.len() > 0)).map(|(p, _)| p.as_path()) }
    fn say_log(&self) { if let Some(p) = self.logged() { note(&tr!("日志：{}", "log: {}", p.display())); } }
    /// What VAUR has found to be unsafe and nobody has allowed.
    fn refused<'p>(&self, p: &'p Plan) -> Vec<&'p simaur::Part> { p.aur.iter().filter(|a| matches!(a.recipe.verdict, Verdict::Unsafe { .. }) && !self.a.unsafe_too.iter().any(|n| *n == a.recipe.base || a.packages.iter().any(|q| q.0 == *n))).collect() }
    fn shut_in(&self) -> Result<(), Fail> { if self.a.sandbox && !self.o.sandbox { Err(Fail::Sandbox) } else { Ok(()) } }
    /// Whether what's to be saved has a place, before it's fetched.
    fn is_free(&self) -> Result<(), Fail> { match &self.a.dir { Some(d) if self.rooted(|| fs::read_dir(d).is_ok_and(|mut l| l.next().is_some()) || d.is_file()) => Err(Fail::Other(tr!("{} 不是空目录。", "{} isn't an empty folder.", d.display()))), _ => Ok(()) } }
    fn rooted<T>(&self, f: impl FnOnce() -> T) -> T { match &self.user { Some(u) => u.as_root(f), None => f() } }
    fn show(&self, u: &Updates) {
        if !u.list.is_empty() { put(&words::updates(u, colour())); } else if u.unchecked.is_empty() { note(&tr!("AUR 软件包均为最新版本。", "all AUR packages are up to date.")); } else { note(&tr!("未发现可更新的 AUR 软件包。", "no AUR updates found.")); }
        if let Some(why) = &u.why { warn(&if let Fail::Offline = why { let aur = self.o.aur.trim_start_matches("https://"); tr!("无法连接 {aur}。", "couldn't connect to {aur}.") } else { failed(why) }); }
        if !u.unchecked.is_empty() { warn(&words::unchecked(&u.unchecked)); }
        if !u.missing.is_empty() { warn(&tr!("AUR 中没有以下已安装的软件包：{}", "these installed packages aren't in the AUR: {}", u.missing.join(" "))); }
    }
    fn warn_about(&self, p: &Plan) {
        if !p.aur.is_empty() && !p.sandbox { warn(&tr!("沙盒不可用，AUR 软件包将在沙盒外构建。", "no sandbox available. AUR packages are built outside of one.")); }
        if !p.unchecked.is_empty() { warn(&words::unchecked(&p.unchecked)); }
        if !p.vaur { return; }
        let none: Vec<&str> = p.aur.iter().filter(|a| a.recipe.verdict == Verdict::Unknown).map(|a| a.packages[0].0.as_str()).collect();
        if !none.is_empty() { warn(&tr!("未能取得 VAUR 对以下软件包的判定：{}", "couldn't get VAUR's rating of: {}", none.join(" "))); }
    }

    /// Whether nobody has to say first that they want it all the same.
    fn is_allowed(&self, p: &Plan) -> Result<(), Over> {
        let bad: Vec<String> = self.refused(p).iter().map(|a| a.packages[0].0.clone()).collect();
        if bad.is_empty() { return Ok(()); }
        let v = bad.join(" ");
        wrong(&if self.did.builds { tr!("以下软件包被 VAUR 判定为不安全，未构建：{v}。如果仍要构建，请使用 --unsafe 指定。", "not built, as VAUR rated these unsafe: {v}. Name them with --unsafe to build them anyway.") } else { tr!("以下软件包被 VAUR 判定为不安全，未安装：{v}。如果仍要安装，请使用 --unsafe 指定。", "not installed, as VAUR rated these unsafe: {v}. Name them with --unsafe to install them anyway.") });
        Err(Over::of(&Fail::Unsafe(bad)))
    }
    /// Builds all of it that can be with what's installed, and puts it into a folder. Nothing is installed: whoever wants the rest does that and comes back, and finds there what's done.
    fn make(&mut self, p: &Plan) -> Result<(), Over> {
        let only = self.a.only.as_ref().map(|n| part(p, n).ok_or_else(|| Fail::Missing(vec![n.clone()]))).transpose()?;
        // Whoever takes one after the other says themselves what it is.
        if only.is_none() { put(&words::build(p, colour())); self.warn_about(p); }
        self.is_allowed(p)?;
        let d = self.a.to.clone().unwrap_or_default();
        let mut shelf = self.rooted(|| Shelf::open(&d)).map_err(|e| Over::from(match e.kind() { io::ErrorKind::WouldBlock => Fail::Other(tr!("另一个 simaur 正在使用 {}。", "another simaur is using {}.", d.display())), io::ErrorKind::DirectoryNotEmpty => Fail::Other(tr!("{} 不是空目录。", "{} isn't an empty folder.", d.display())), _ => e.into() }))?;
        let r = self.make_all(p, only, &mut shelf);
        self.shelf = Some(shelf);
        r
    }
    /// Leaves the same in the folder that another program gets.
    fn note_down(&self, end: &Result<(), Over>) -> Result<(), Over> {
        let Some(s) = &self.shelf else { return Ok(()) };
        let error = end.as_ref().err().and_then(|o| o.1.clone());
        Ok(self.rooted(|| s.put(RESULT, &(self.did.json(self.logged(), error).write() + "\n"))).map_err(Fail::from)?)
    }
    fn make_all(&mut self, p: &Plan, only: Option<usize>, shelf: &mut Shelf) -> Result<(), Over> {
        self.did.current.extend(p.current.iter().map(|i| i.name.clone()));
        let mut built: Vec<Built> = self.rooted(|| p.aur.iter().filter_map(|a| shelf.take(a)).flatten().collect());
        let todo: Vec<usize> = only.map_or_else(|| (0..p.aur.len()).collect(), |n| vec![n]).into_iter().filter(|n| !built.iter().any(|b| b.base == p.aur[*n].recipe.base)).collect();
        // Those of the last time, after which something was only to be installed.
        let (mut bad, todo): (Vec<(&Part, Fail)>, Vec<usize>) = (todo.iter().map(|n| &p.aur[*n]).filter(|a| shelf.gave_up(a)).map(|a| (a, Fail::Build { base: a.recipe.base.clone(), why: Why::Failed })).collect(), todo.iter().copied().filter(|n| !shelf.gave_up(&p.aur[*n])).collect());
        self.did.lacks = p.wants(&todo)?;
        let (mut waits, mut end, mut first) = (vec![], None, Vec::<String>::new());
        let now: &[usize] = if self.did.lacks.is_empty() { &todo } else { &[] };
        for (i, n) in now.iter().enumerate() {
            let (a, base) = (&p.aur[*n], &p.aur[*n].recipe.base);
            let v: Vec<&Built> = self.rooted(|| p.awaits(*n, &built).into_iter().filter(|b| !shelf.is_there(b)).collect());
            if !v.is_empty() || p.needs(*n).iter().any(|m| waits.contains(m)) { waits.push(*n); first.extend(v.into_iter().map(|b| b.local.name.clone())); continue; }
            if only.is_none() { note(&tr!("正在构建 {base}（{}/{}）", "building {base} ({}/{})", i + 1, now.len())); }
            let had = built.len();
            let (is_built, r) = match self.build(p, *n, &mut built) { Ok(()) => (true, self.rooted(|| shelf.keep(a, &built[had..]))), r => (false, r) };
            // Where one can't be put, no other can.
            if let Err(f) = r { wrong(&failed(&f)); let is_end = is_built || is_end(&f); if is_end { end = Some(f.clone()); } bad.push((a, f)); if is_end { break; } }
        }
        // It may have been cut off while it was put there.
        self.rooted(|| built.retain(|b| shelf.path(b).exists()));
        let ready: Vec<&Built> = self.rooted(|| p.done(&built).into_iter().filter(|b| !shelf.is_there(b) && (first.is_empty() || first.contains(&b.local.name))).collect());
        let verdict = |b: &Built| p.aur.iter().find(|a| a.recipe.base == b.base).map_or("", |a| a.recipe.verdict.name());
        self.did.packages = ready.iter().map(|b| [("name", (&b.local.name).into()), ("version", (&b.local.version).into()), ("file", (&*shelf.path(b).to_string_lossy()).into()), ("base", (&b.base).into()), ("for", p.why(b).name().into()), ("verdict", verdict(b).into()), ("size", b.size.into()), ("sum", (&b.sum).into())].into()).collect();
        self.did.removes = p.remove.iter().filter(|g| ready.iter().any(|b| b.local.name == g.by)).map(|g| [("name", (&g.name).into()), ("version", (&g.version).into()), ("by", (&g.by).into()), ("automatic", g.automatic.into())].into()).collect();
        self.did.failed = bad.iter().flat_map(|(a, f)| a.packages.iter().map(|q| (q.0.clone(), f.clone()))).collect();
        let waits = !self.did.lacks.is_empty() || !waits.is_empty();
        // Nobody would know what for.
        if waits && self.did.lacks.is_empty() && ready.is_empty() && end.is_none() { return Err(Fail::Changed.into()); }
        let failed: Vec<&Part> = bad.iter().filter(|b| waits && matches!(b.1, Fail::Build { why: Why::Failed, .. })).map(|b| b.0).collect();
        self.rooted(|| shelf.give_up(&failed))?;
        let names: Vec<&str> = if self.did.lacks.is_empty() { ready.iter().map(|b| b.local.name.as_str()).collect() } else { self.did.lacks.iter().map(String::as_str).collect() };
        if only.is_none() && self.did.lacks.is_empty() && !ready.is_empty() { done(&tr!("已构建：{}", "built: {}", names.join(" "))); note(&tr!("软件包保存在 {}", "the packages are in {}", self.a.to.as_deref().unwrap_or(Path::new("")).display())); }
        if end.is_none() && waits {
            // Another program knows that by the code.
            if !self.a.json { warn(&if self.did.lacks.is_empty() { tr!("其余软件包需要以上软件包，请安装它们，然后重新运行同一条命令。", "the rest needs these packages. Install them, then run the same command again.") } else { tr!("构建需要以下软件包，请安装它们，然后重新运行同一条命令：{}", "these packages are needed first. Install them, then run the same command again: {}", names.join(" ")) }); }
            return Err(Over(WAITS, Some(words::error("waits", &names))));
        }
        match end.as_ref().or(bad.first().map(|b| &b.1)) { Some(f) => { self.say_log(); Err(Over::of(f)) } None => Ok(()) }
    }
    /// Builds one of them, and says what there's to say about that.
    fn build(&mut self, p: &Plan, n: usize, built: &mut Vec<Built>) -> Result<(), Fail> {
        if let Some(u) = &mut self.user { u.is_known(); }
        let (had, log, mut paint) = (built.len(), self.log.as_ref().map(|l| &l.1), colour().then(words::Paint::default));
        let tells = &mut |s: Step| match s {
            Step::Says(b) => { let b = &*match &mut paint { Some(p) if log.is_none() => p.pass(b).into(), _ => std::borrow::Cow::Borrowed(b) }; match log { Some(mut l) => l.write_all(b), None if is_aside() => io::stderr().write_all(b), None => io::stdout().write_all(b).and_then(|()| io::stdout().flush()) }.ok(); }
            Step::Made(n) => { self.rooted(|| n.keep(&self.o)).ok(); }
            _ => {}
        };
        p.build(n, built, &self.o, &STOP, tells)?;
        for b in &built[had..] { for o in &b.odd { warn(&words::odd(&b.local, o)); } }
        Ok(())
    }

    fn install(&mut self, p: &Plan) -> Result<(), Over> {
        put(&words::plan(p, colour()));
        self.warn_about(p);
        self.is_allowed(p)?;
        if !self.a.yes { ask()?; }
        // Once this runs, nobody cleans up any more. Until then what was there may have gone, as somebody else had only built with it.
        let mut root = Root::start(&mut self.as_root()?, &STOP).map_err(|f| { let o = Over::from(f); self.say_log(); o })?;
        if !p.is_still() { root.end(); return Err(if self.a.yes && self.a.dir.is_none() && matches!(self.a.what, What::Install) { Over(AGAIN, None) } else { Fail::Changed.into() }); }
        self.did.current.extend(p.current.iter().map(|i| i.name.clone()));
        let (mut built, mut came, mut bad) = (vec![], vec![], vec![]);
        let mut r = self.steps(p, &mut root, &mut built, &mut came, &mut bad);
        let gone = root.end();
        if !gone.is_empty() { note(&tr!("已移除构建依赖：{}", "removed build dependencies: {}", gone.join(" "))); }
        // Of what was to be built, one that was there before may still be the old one.
        let has = simaur::locals();
        let of = |n: &str| has.iter().find(|l| l.name == n);
        let (mut yes, mut no) = (vec![], vec![]);
        for q in &p.repository { if q.why == For::Asked { if of(&q.item.name).is_some() { yes.push(q.item.name.as_str()) } else { no.push((q.item.name.as_str(), None)) } } }
        for a in &p.aur { for (n, w) in &a.packages { if *w == For::Asked { if of(n).is_some_and(|l| built.iter().any(|b: &Built| b.local.name == *n && b.local.version == l.version)) { yes.push(n) } else { no.push((n, Some(&a.recipe.base))) } } } }
        // Nothing went wrong, and still it isn't as it was to be.
        if r.is_ok() && !no.is_empty() { wrong(&failed(&Fail::Changed)); r = Err(Fail::Changed); }
        if !yes.is_empty() { done(&tr!("已安装：{}", "installed: {}", yes.join(" "))); }
        if !self.did.marked.is_empty() { let v = self.did.marked.join(" "); done(&if p.asdeps { tr!("已保留为依赖：{v}", "kept as dependencies: {v}") } else { tr!("已标记为单独指定安装：{v}", "marked as explicitly installed: {v}") }); }
        if !no.is_empty() { wrong(&tr!("未安装：{}", "not installed: {}", no.iter().map(|n| n.0).collect::<Vec<_>>().join(" "))); }
        if r.is_err() { self.say_log(); }
        let why = |n: &str| p.repository.iter().find(|q| q.item.name == n).map(|q| (q.why, None)).or_else(|| p.aur.iter().find_map(|a| Some((a.packages.iter().find(|q| q.0 == n)?.1, Some(a.recipe.verdict.name()))))).filter(|w| w.0 != For::Build);
        for i in came { if let Some((w, verdict)) = why(&i.name) && of(&i.name).is_some_and(|l| l.version == i.version) { self.did.installed.push((i, w, verdict)); } }
        self.did.removed.extend(p.remove.iter().filter(|g| of(&g.name).is_none()).map(|g| Item { repo: "local".into(), name: g.name.clone(), version: g.version.clone() }));
        if let Err(f) = &r { self.did.failed.extend(no.iter().map(|(n, b)| ((*n).to_owned(), bad.iter().find(|x: &&(String, Fail)| Some(&x.0) == *b).map_or(f, |x| &x.1).clone()))); }
        r.map_err(|f| Over::of(&f))
    }
    /// All of it, one after the other. `came` is what was installed, and `bad` the recipes that something went wrong with. The first of these reasons is the one it ends with.
    fn steps(&mut self, p: &Plan, root: &mut Root, built: &mut Vec<Built>, came: &mut Vec<Item>, bad: &mut Vec<(String, Fail)>) -> Result<(), Fail> {
        let tell = &mut |t| if let Some(s) = words::told(t) { note(&s) };
        let say = |f: Fail| { wrong(&failed(&f)); f };
        if let Some(a) = p.before() {
            let own: Vec<&str> = p.repository.iter().filter(|q| q.why == For::Asked).map(|q| q.item.name.as_str()).collect();
            if !a.want.is_empty() { note(&if own.is_empty() { tr!("正在安装依赖", "installing dependencies") } else { tr!("正在安装 {}", "installing {}", own.join(" ")) }); }
            root.run(&a, &STOP, tell).map_err(say)?;
            came.extend(a.want.into_iter().map(|w| w.0));
            self.did.marked.extend(a.mark.into_iter().map(|m| m.0.name));
        }
        for (n, part) in p.aur.iter().enumerate() {
            note(&tr!("正在构建 {}（{}/{}）", "building {} ({}/{})", part.recipe.base, n + 1, p.aur.len()));
            let r = self.build(p, n, built).and_then(|()| {
                if let Some(a) = p.after(n, built) {
                    note(&tr!("正在安装 {}", "installing {}", a.want.iter().map(|w| w.0.name.as_str()).collect::<Vec<_>>().join(" ")));
                    root.run(&a, &STOP, tell)?;
                    came.extend(a.want.into_iter().map(|w| w.0));
                }
                Ok(())
            });
            // What others need may still be built if one of them can't be, unless nothing can.
            if let Err(f) = r.map_err(say) { let end = is_end(&f); bad.push((part.recipe.base.clone(), f.clone())); if end { return Err(f); } }
        }
        bad.first().map_or(Ok(()), |b| Err(b.1.clone()))
    }
    /// How this program is started again as root.
    fn as_root(&self) -> Result<Command, Over> {
        let mut c = if self.user.is_some() { let mut c = Command::new(&self.me); User::start_as_root(&mut c); c } else { let mut c = Command::new(&self.a.sudo[0]); c.args(&self.a.sudo[1..]).arg(&self.me); c };
        let to = match &self.log { Some((_, f)) => f.try_clone().map(Stdio::from), None if is_aside() => io::stderr().as_fd().try_clone_to_owned().map(Stdio::from), None => io::stdout().as_fd().try_clone_to_owned().map(Stdio::from) };
        c.arg("as-root").stderr(to.map_err(Fail::from)?);
        Ok(c)
    }
}
/// A log of nothing would only take the place of one that says something.
impl Drop for Run { fn drop(&mut self) { if let Some((p, f)) = self.log.take() && f.metadata().is_ok_and(|m| m.len() == 0) { self.rooted(|| { fs::remove_file(&p).ok(); p.parent().map(fs::remove_dir); }); } } }
/// Whether nothing else can be built either after that.
fn is_end(f: &Fail) -> bool { matches!(f, Fail::Stopped | Fail::Space | Fail::Locked | Fail::Sandbox | Fail::Root | Fail::Lost) }
/// Which part it is, by the name of its recipe or of one of its packages.
fn part(p: &Plan, n: &str) -> Option<usize> { p.aur.iter().position(|a| a.recipe.base == n).or_else(|| p.aur.iter().position(|a| a.packages.iter().any(|q| q.0 == n))) }
/// Whether it's to go on. Only somebody at a terminal can say so.
fn ask() -> Result<(), Over> {
    if !io::stdin().is_terminal() { wrong(&tr!("无法在非交互环境中确认安装，请使用 --yes。", "can't ask without a terminal. Use --yes.")); return Err(refused()); }
    let s = tr!("是否继续安装？[Y/n] ", "Install? [Y/n] ");
    put(&if colour() { format!("\x1b[1;33m{s}\x1b[0m") } else { s });
    let mut f = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    // SAFETY: a descriptor of ours.
    while unsafe { libc::poll(&mut f, 1, 100) } < 1 { if STOP.load(Relaxed) { put("\n"); return Err(Fail::Stopped.into()); } }
    let mut l = String::new();
    let n = io::stdin().read_line(&mut l).unwrap_or(0);
    if n > 0 && matches!(l.trim().to_lowercase().as_str(), "" | "y" | "yes") { return Ok(()); }
    if n == 0 { put("\n"); }
    note(&tr!("已取消安装。", "nothing was installed."));
    Err(refused())
}
fn refused() -> Over { Over(REFUSED, Some(words::error("refused", &[]))) }
/// A new file for all that others say, in place of the oldest ones.
fn log(cache: &Path) -> Result<(PathBuf, File), Fail> {
    let d = cache.join("log");
    fs::create_dir_all(&d)?;
    let mut old: Vec<PathBuf> = fs::read_dir(&d)?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "log")).collect();
    old.sort();
    for p in old.iter().rev().skip(LOGS - 1) { fs::remove_file(p).ok(); }
    let (mut t, now) = (unsafe { std::mem::zeroed::<libc::tm>() }, unsafe { libc::time(std::ptr::null_mut()) });
    // SAFETY: both are ours.
    unsafe { libc::localtime_r(&now, &mut t); }
    let p = d.join(format!("{:04}{:02}{:02}-{:02}{:02}{:02}-{}.log", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec, std::process::id()));
    Ok((p.clone(), File::options().append(true).create(true).open(&p)?))
}
