//! From what it was told to how it ended.

mod args;
mod user;
mod words;

use std::fs::{self, File};
use std::io::{self, IsTerminal, Write};
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use simaur::{Built, Fail, MANY, Options, Plan, Root, Step, Updates, Verdict};

use args::{Args, What};
use user::User;
use words::{code, failed, tr};

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: i32) { STOP.store(true, Relaxed); }

const USAGE: u8 = 2;
const REFUSED: u8 = 3;
const UNSAFE: u8 = 5;
const STOPPED: u8 = 130;
/// After these nothing else is tried: nobody agreed, or it'd be the same again.
const ENDS: [u8; 6] = [REFUSED, 9, 10, 11, 14, STOPPED];
/// As many logs are kept.
const LOGS: usize = 10;

/// How it's said: with a tag, and what's gone wrong apart from the rest.
fn say(tag: (&str, &str), colour: &str, err: bool, s: &str) {
    let t = if words::chinese() { tag.0 } else { tag.1 };
    let is = if err { io::stderr().is_terminal() } else { io::stdout().is_terminal() };
    let l = if is { format!("\x1b[1;{colour}m[{t}]\x1b[0m {s}\n") } else { format!("[{t}] {s}\n") };
    // Whoever listened may be gone, which is no reason to stop half way.
    if err { io::stderr().write_all(l.as_bytes()).ok(); } else { io::stdout().write_all(l.as_bytes()).ok(); }
}
fn note(s: &str) { say(("消息", "info"), "34", false, s); }
fn done(s: &str) { say(("成功", "done"), "32", false, s); }
fn warn(s: &str) { say(("注意", "note"), "33", true, s); }
fn wrong(s: &str) { say(("错误", "error"), "31", true, s); }
fn put(s: &str) { io::stdout().write_all(s.as_bytes()).and_then(|()| io::stdout().flush()).ok(); }
fn colour() -> bool { io::stdout().is_terminal() }

/// Why it ends, as a number, once that has been said.
struct Over(u8);
impl From<Fail> for Over { fn from(f: Fail) -> Self { wrong(&failed(&f)); Over(code(&f)) } }

pub fn main() -> u8 {
    let a = match args::read(std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned())) { Ok(a) => a, Err(e) => { wrong(&e); eprint!("{}", tr!("请运行 simaur --help 查看用法。\n", "Run simaur --help for the usage.\n")); return USAGE; } };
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
    match Run::new(a).and_then(|mut r| r.go()) { Ok(()) => 0, Err(Over(n)) => n }
}

struct Run { a: Args, o: Options, user: Option<User>, /** This program itself. */ me: PathBuf, log: Option<(PathBuf, File)> }
impl Run {
    fn new(a: Args) -> Result<Run, Over> {
        let usage = |s: String| { wrong(&s); Over(USAGE) };
        let me = std::env::current_exe().map_err(Fail::from)?;
        let root = user::is_root();
        if a.user.is_some() && !root { return Err(usage(tr!("只有以 root 身份运行时才能使用 --user。", "--user is only for root."))); }
        if let Some(n) = a.user.as_ref().filter(|n| user::ordinary(n).is_none()) { return Err(usage(tr!("用户 {n} 不存在，或者是 root。", "there's no user {n}, or it's root."))); }
        // Whoever builds has nothing there that stays.
        if a.keep_sources && root { return Err(usage(tr!("以 root 身份运行时不能使用 --keep-sources。", "--keep-sources isn't for root."))); }
        let var = |k| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
        let cache = if root { "/var/cache/simaur".into() } else { var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache"))).ok_or_else(|| usage(tr!("未设置 HOME。", "HOME isn't set.")))?.join("simaur") };
        let log = if a.quiet { Some(log(&cache)?) } else { None };
        let user = if root { Some(User::new(a.user.as_deref()).map_err(|e| { wrong(&e); Over(1) })?) } else { None };
        // Where root's builds work goes at the end, but this stays.
        let notes = cache.join("made");
        let mut o = Options::new(user.as_ref().and_then(|u| Some(u.room.as_ref()?.path().to_owned())).unwrap_or(cache));
        (o.asdeps, o.partial, o.history, o.rebuild, o.prefer) = (a.asdeps, a.partial, a.history, a.rebuild, a.prefer.clone());
        (o.vaur, o.keep_sources, o.notes) = (!a.no_vaur, a.keep_sources, notes);
        // Whoever isn't asked has to have said it before.
        o.keeps = a.yes && !a.replace;
        if let Some(u) = &a.aur { o.aur = u.clone(); }
        if let Some(p) = &a.conf { o.settings(p, &STOP).map_err(|f| if f == Fail::Stopped { f.into() } else { usage(tr!("无法读取 {}，或者它的内容无效。", "{} can't be read, or it isn't valid.", p.display())) })?; }
        Ok(Run { a, o, user, me, log })
    }
    fn go(&mut self) -> Result<(), Over> {
        match self.a.what {
            What::Plan | What::Fetch => {
                let p = self.for_json(|r| { r.shut_in()?; r.is_free()?; let p = simaur::plan(&r.a.names, &r.o, &STOP)?; if let Some(d) = &r.a.dir { r.rooted(|| p.save(d))?; } Ok(p) })?;
                if self.a.json { put(&(p.json()?.write() + "\n")); } else { put(&words::plan(&p, colour())); self.warn_about(&p); if let Some(d) = &self.a.dir { done(&tr!("已保存到 {}", "saved to {}", d.display())); } }
                match p.left.first() { Some((_, why)) if p.names.is_empty() => Err(Over(code(why))), _ => Ok(()) }
            }
            What::Updates => {
                let u = self.for_json(|r| simaur::updates(&r.o, &STOP))?;
                if self.a.json { put(&(u.json().write() + "\n")); } else { self.show(&u); }
                Ok(())
            }
            What::Update => {
                self.shut_in()?;
                let u = simaur::updates(&self.o, &STOP)?;
                self.show(&u);
                let mut rest: Vec<(&str, &str)> = u.list.iter().filter(|u| !u.ignored).map(|u| (u.name.as_str(), u.old.as_str())).collect();
                let (mut many, mut left, mut end) = (MANY, vec![], Ok(()));
                // As many of them at once as one plan can hold with all they need.
                while !rest.is_empty() {
                    let now = rest.len().min(many);
                    let mut p = match u.plan(&rest[..now].iter().map(|n| n.0.to_owned()).collect::<Vec<_>>(), &self.o, &STOP) { Err(Fail::Many) if now > 1 => { many = now / 2; continue; } p => p? };
                    rest.drain(..now);
                    let r = self.partly(&mut p);
                    left.append(&mut p.left);
                    if let Err(Over(n)) = &r && ENDS.contains(n) { return r; }
                    end = end.and(r);
                    // Another one may have needed some of these.
                    let has = simaur::locals();
                    let is_old = |n: &str, old: &str| has.iter().any(|l| l.name == n && l.version == old);
                    rest.retain(|n| is_old(n.0, n.1));
                    left.retain(|l| u.list.iter().any(|u| u.name == l.0 && is_old(&u.name, &u.old)));
                }
                self.say_left(&left, end)
            }
            _ => {
                self.shut_in()?;
                let p = match self.a.dir.clone() { Some(d) => self.skipped(self.rooted(|| Plan::load(&d, self.a.id.as_deref()))?)?, None => simaur::plan(&self.a.names, &self.o, &STOP)? };
                if !p.aur.is_empty() && p.sandbox && !self.o.sandbox { return Err(Fail::Sandbox.into()); }
                if !p.aur.is_empty() && self.a.sandbox && !p.sandbox { wrong(&tr!("安装计划不使用沙盒，请重新运行 simaur fetch。", "this was planned without a sandbox. Run simaur fetch again.")); return Err(Over(code(&Fail::Sandbox))); }
                if self.o.keeps && let Some(why) = p.unasked() { return Err(why.into()); }
                if !self.a.partial { return self.go_on(&p); }
                let mut p = p;
                let r = self.partly(&mut p);
                if let Err(Over(n)) = &r && ENDS.contains(n) { return r; }
                self.say_left(&p.left, r)
            }
        }
    }
    /// Without those nobody wants after all.
    fn skipped(&self, p: Plan) -> Result<Plan, Fail> {
        if self.a.skip.is_empty() { return Ok(p); }
        let of = |n: &String| p.aur.iter().find(|a| a.recipe.base == *n || a.packages.iter().any(|q| q.0 == *n)).map(|a| a.recipe.base.as_str());
        let none: Vec<String> = self.a.skip.iter().filter(|n| of(n).is_none()).cloned().collect();
        if !none.is_empty() { return Err(Fail::Missing(none)); }
        let q = p.without(&self.a.skip.iter().filter_map(of).collect::<Vec<_>>(), &self.o, &STOP)?;
        let too: Vec<&str> = p.names.iter().filter(|n| !q.names.contains(n) && !self.a.skip.iter().any(|s| of(s) == of(n))).map(String::as_str).collect();
        if !too.is_empty() { warn(&tr!("以下软件包需要已跳过的软件包，因此也已跳过：{}", "also left out, as they need what was left out: {}", too.join(" "))); }
        Ok(q)
    }
    fn go_on(&mut self, p: &Plan) -> Result<(), Over> {
        let is_done = if self.a.dir.is_some() { p.is_done() } else { p.repository.is_empty() && p.aur.is_empty() && p.mark.is_empty() };
        if !is_done { return self.install(p); }
        if !p.unchecked.is_empty() { warn(&words::unchecked(p)); }
        note(&if p.names.is_empty() { tr!("没有需要安装的软件包。", "there's nothing to install.") } else if p.current.is_empty() { tr!("已安装，无需更新：{}", "installed and up to date: {}", p.names.join(" ")) } else { words::current(&p.current) });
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
    fn say_left(&self, left: &[(String, Fail)], end: Result<(), Over>) -> Result<(), Over> {
        for (n, why) in left { wrong(&tr!("已跳过 {n}：{}", "left out {n}: {}", failed(why))); }
        end?;
        left.first().map_or(Ok(()), |(_, why)| Err(Over(code(why))))
    }
    /// What VAUR has found to be unsafe and nobody has allowed.
    fn refused<'p>(&self, p: &'p Plan) -> Vec<&'p simaur::Part> { p.aur.iter().filter(|a| matches!(a.recipe.verdict, Verdict::Unsafe { .. }) && !self.a.unsafe_too.iter().any(|n| *n == a.recipe.base || a.packages.iter().any(|q| q.0 == *n))).collect() }
    /// Another program gets to know what went wrong the same way as all else.
    fn for_json<T>(&self, f: impl FnOnce(&Self) -> Result<T, Fail>) -> Result<T, Over> { f(self).map_err(|e| { if self.a.json { put(&(words::json(&e).write() + "\n")); } e.into() }) }
    fn shut_in(&self) -> Result<(), Fail> { if self.a.sandbox && !self.o.sandbox { Err(Fail::Sandbox) } else { Ok(()) } }
    /// Whether what's to be saved has a place, before it's fetched.
    fn is_free(&self) -> Result<(), Fail> { match &self.a.dir { Some(d) if self.rooted(|| fs::read_dir(d).is_ok_and(|mut l| l.next().is_some()) || d.is_file()) => Err(Fail::Other(tr!("{} 不是空目录。", "{} isn't an empty folder.", d.display()))), _ => Ok(()) } }
    fn rooted<T>(&self, f: impl FnOnce() -> T) -> T { match &self.user { Some(u) => u.as_root(f), None => f() } }
    fn show(&self, u: &Updates) {
        if u.list.is_empty() { note(&tr!("AUR 软件包均为最新版本。", "all AUR packages are up to date.")); } else { put(&words::updates(u, colour())); }
        if !u.missing.is_empty() { warn(&tr!("AUR 中没有以下已安装的软件包：{}", "these installed packages aren't in the AUR: {}", u.missing.join(" "))); }
    }
    fn warn_about(&self, p: &Plan) {
        if !p.aur.is_empty() && !p.sandbox { warn(&tr!("沙盒不可用，AUR 软件包将在沙盒外构建。", "no sandbox available. AUR packages are built outside of one.")); }
        if !p.unchecked.is_empty() { warn(&words::unchecked(p)); }
        if !p.vaur { return; }
        let none: Vec<&str> = p.aur.iter().filter(|a| a.recipe.verdict == Verdict::Unknown).map(|a| a.packages[0].0.as_str()).collect();
        if !none.is_empty() { warn(&tr!("未能取得 VAUR 对以下软件包的判定：{}", "couldn't get VAUR's rating of: {}", none.join(" "))); }
    }

    fn install(&mut self, p: &Plan) -> Result<(), Over> {
        put(&words::plan(p, colour()));
        self.warn_about(p);
        let bad: Vec<&str> = self.refused(p).iter().map(|a| a.packages[0].0.as_str()).collect();
        if !bad.is_empty() { wrong(&tr!("以下软件包被 VAUR 判定为不安全，未安装：{}。如果仍要安装，请使用 --unsafe 指定。", "not installed, as VAUR rated these unsafe: {}. Name them with --unsafe to install them anyway.", bad.join(" "))); return Err(Over(UNSAFE)); }
        if !self.a.yes { ask()?; }
        // Once this runs, nobody cleans up any more. Until then what's to be marked may have gone, as somebody else had only built with it.
        let mut root = Root::start(&mut self.as_root()?, &STOP)?;
        let has = simaur::locals();
        if self.a.yes && self.a.dir.is_none() && !p.mark.iter().all(|m| has.iter().any(|l| l.name == m.name)) {
            root.end();
            let p = simaur::plan(&p.names, &self.o, &STOP)?;
            return self.install(&p);
        }
        let mut built = vec![];
        let r = self.steps(p, &mut root, &mut built);
        let gone = root.end();
        if !gone.is_empty() { note(&tr!("已移除构建依赖：{}", "removed build dependencies: {}", gone.join(" "))); }
        // Of what was to be built, one that was there before may still be the old one.
        let has = simaur::locals();
        let of = |n: &str| has.iter().find(|l| l.name == n);
        let (mut yes, mut no) = (vec![], vec![]);
        for q in &p.repository { if q.why == simaur::For::Asked { if of(&q.item.name).is_some() { yes.push(q.item.name.as_str()) } else { no.push(q.item.name.as_str()) } } }
        for (n, w) in p.aur.iter().flat_map(|a| &a.packages) { if *w == simaur::For::Asked { if of(n).is_some_and(|l| built.iter().any(|b: &Built| b.local.name == *n && b.local.version == l.version)) { yes.push(n) } else { no.push(n) } } }
        if !yes.is_empty() { done(&tr!("已安装：{}", "installed: {}", yes.join(" "))); }
        if r.is_ok() && !p.mark.is_empty() { let v = words::names(&p.mark); done(&if p.asdeps { tr!("已保留为依赖：{v}", "kept as dependencies: {v}") } else { tr!("已标记为单独指定安装：{v}", "marked as explicitly installed: {v}") }); }
        if !no.is_empty() { wrong(&tr!("未安装：{}", "not installed: {}", no.join(" "))); }
        if let (Err(_), Some((l, _))) = (&r, &self.log) { note(&tr!("日志：{}", "log: {}", l.display())); }
        r
    }
    fn steps(&mut self, p: &Plan, root: &mut Root, built: &mut Vec<Built>) -> Result<(), Over> {
        let tell = &mut |t| if let Some(s) = words::told(t) { note(&s) };
        if let Some(a) = p.before() {
            let own: Vec<&str> = p.repository.iter().filter(|q| q.why == simaur::For::Asked).map(|q| q.item.name.as_str()).collect();
            if !a.want.is_empty() { note(&if own.is_empty() { tr!("正在安装依赖", "installing dependencies") } else { tr!("正在安装 {}", "installing {}", own.join(" ")) }); }
            root.run(&a, &STOP, tell)?;
        }
        let mut end = None;
        for (n, part) in p.aur.iter().enumerate() {
            note(&tr!("正在构建 {}（{}/{}）", "building {} ({}/{})", part.recipe.base, n + 1, p.aur.len()));
            if let Some(u) = &mut self.user { u.is_known(); }
            let had = built.len();
            let log = self.log.as_ref().map(|l| &l.1);
            let tells = &mut |s: Step| match s { Step::Says(b) => { match log { Some(mut l) => l.write_all(b), None => io::stdout().write_all(b).and_then(|()| io::stdout().flush()) }.ok(); } Step::Made(n) => { self.rooted(|| n.keep(&self.o)).ok(); } _ => {} };
            let r = p.build(n, built, &self.o, &STOP, tells).and_then(|()| {
                for b in &built[had..] { for o in &b.odd { warn(&words::odd(&b.local.name, o)); } }
                if let Some(a) = p.after(n, built) { note(&tr!("正在安装 {}", "installing {}", a.want.iter().map(|w| w.0.name.as_str()).collect::<Vec<_>>().join(" "))); root.run(&a, &STOP, tell)?; }
                Ok(())
            });
            // What others need may still be built if one of them can't be, unless nothing can.
            if let Err(f) = r { match f { Fail::Stopped | Fail::Space | Fail::Locked | Fail::Sandbox | Fail::Root | Fail::Lost => return Err(f.into()), f => { let o = Over::from(f); end.get_or_insert(o); } } }
        }
        end.map_or(Ok(()), Err)
    }
    /// How this program is started again as root.
    fn as_root(&self) -> Result<Command, Over> {
        let mut c = if self.user.is_some() { let mut c = Command::new(&self.me); User::start_as_root(&mut c); c } else { let mut c = Command::new(&self.a.sudo[0]); c.args(&self.a.sudo[1..]).arg(&self.me); c };
        let to = match &self.log { Some((_, f)) => f.try_clone().map(Stdio::from), None => io::stdout().as_fd().try_clone_to_owned().map(Stdio::from) };
        c.arg("as-root").stderr(to.map_err(Fail::from)?);
        Ok(c)
    }
}
/// A log of nothing would only take the place of one that says something.
impl Drop for Run { fn drop(&mut self) { if let Some((p, f)) = self.log.take() && f.metadata().is_ok_and(|m| m.len() == 0) { self.rooted(|| { fs::remove_file(&p).ok(); p.parent().map(fs::remove_dir); }); } } }
/// Whether it's to go on. Only somebody at a terminal can say so.
fn ask() -> Result<(), Over> {
    if !io::stdin().is_terminal() { wrong(&tr!("无法在非交互环境中确认安装，请使用 --yes。", "can't ask without a terminal. Use --yes.")); return Err(Over(REFUSED)); }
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
    Err(Over(REFUSED))
}
/// A new file for all that others say, in place of the oldest ones.
fn log(cache: &std::path::Path) -> Result<(PathBuf, File), Fail> {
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
