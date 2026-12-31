//! All that's said, in Chinese or English.

use std::sync::OnceLock;

use simaur::{Fail, Item, Json, Odd, Plan, Told, Updates, Verdict, Why};

/// Whether it's Chinese, by the same rules as pacman's.
pub fn chinese() -> bool {
    static IS: OnceLock<bool> = OnceLock::new();
    *IS.get_or_init(|| is_chinese(&|k| std::env::var(k).unwrap_or_default()))
}
fn is_chinese(of: &dyn Fn(&str) -> String) -> bool {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().map(of).find(|v| !v.is_empty()).unwrap_or_default();
    if locale.is_empty() || locale == "POSIX" || locale == "C" || locale.starts_with("C.") { return false; }
    let first = of("LANGUAGE").split(':').next().unwrap_or("").to_owned();
    (if first.is_empty() { locale } else { first }).starts_with("zh")
}
macro_rules! tr { ($zh:literal, $en:literal $(, $($more:tt)*)?) => { if $crate::cli::words::chinese() { format!($zh $(, $($more)*)?) } else { format!($en $(, $($more)*)?) } } }
pub(crate) use tr;

/// How the command ends, in numbers that stay the same.
pub fn code(f: &Fail) -> u8 {
    match f {
        Fail::Missing(_) => 4, Fail::Unsafe(_) => 5, Fail::Needs { .. } | Fail::Cycle(_) | Fail::Arch(_) | Fail::Conflict(..) | Fail::Breaks { .. } | Fail::Files => 6, Fail::Offline | Fail::Server(_) | Fail::Busy(_) => 7, Fail::Build { .. } => 8,
        Fail::Root => 9, Fail::Locked => 10, Fail::Space => 11, Fail::Changed => 12, Fail::Outdated(_) => 13, Fail::Sandbox => 14, Fail::Recipe(_) => 15, Fail::Removes { .. } => 16, Fail::Stopped => 130, Fail::Many | Fail::Lost | Fail::Other(_) => 1,
    }
}
/// Why it ends, for other programs. What isn't a `Fail` has a name as well.
pub fn json(error: Json) -> Json { [("format", 1u64.into()), ("error", error)].into() }
pub fn error(kind: &str, names: &[&str]) -> Json { [("kind", kind.into()), ("names", names.iter().map(|n| Json::from(*n)).collect::<Vec<_>>().into())].into() }

pub fn failed(f: &Fail) -> String {
    let all = |v: &[String]| v.join(" ");
    match f {
        Fail::Missing(v) => tr!("未找到软件包：{}", "packages not found: {}", all(v)),
        Fail::Needs { what, by } if by.is_empty() => tr!("未找到依赖 {what}。", "dependency {what} not found."),
        Fail::Needs { what, by } => tr!("未找到 {by} 需要的依赖 {what}。", "dependency {what} of {by} not found."),
        Fail::Cycle(v) => tr!("以下软件包存在循环依赖，无法构建：{}", "these packages depend on each other and can't be built: {}", all(v)),
        Fail::Arch(n) => tr!("{n} 不支持当前的处理器架构。", "{n} doesn't support this architecture."),
        Fail::Conflict(a, b) => tr!("{a} 与 {b} 冲突，不能同时安装。", "{a} and {b} are in conflict and can't be installed together."),
        Fail::Breaks { broken: v, .. } => tr!("安装会破坏以下已安装软件包的依赖：{}", "installing would break the dependencies of: {}", all(v)),
        Fail::Removes { by, gone } => tr!("安装 {by} 需要移除已安装的 {}。使用 --replace 可以允许移除。", "installing {by} would remove {}, which is installed. Use --replace to allow that.", all(gone)),
        Fail::Outdated(_) => tr!("需要先更新系统，请运行 pacman -Syu。", "the system has to be updated first. Run pacman -Syu."),
        Fail::Recipe(b) => tr!("{b} 的构建文件无效。", "the build files of {b} are invalid."),
        Fail::Offline => tr!("网络连接失败。", "couldn't connect to the network."),
        Fail::Server(s) => tr!("{s} 未返回有效内容，请稍后重试。", "{s} didn't return anything valid. Try again later."),
        Fail::Busy(s) => tr!("{s} 拒绝了请求，因为请求过多。请稍后重试。", "{s} refused, as there have been too many requests. Try again later."),
        Fail::Build { base, why } => match why {
            Why::Sources => tr!("无法下载 {base} 的源文件。", "couldn't download the sources of {base}."), Why::Sums => tr!("{base} 的源文件与校验值不符。", "the sources of {base} don't match their checksums."),
            Why::Signature => tr!("无法验证 {base} 的源文件签名。", "couldn't verify the signatures of {base}'s sources."), Why::Older { name, made, has } => tr!("构建出的 {name} 版本为 {made}，低于已安装的版本 {has}，因此未安装。", "{name} was built as {made}, which is older than the installed {has}, so it wasn't installed."), Why::Lacks(n) => tr!("构建 {base} 后未生成软件包 {n}。", "building {base} didn't produce the package {n}."),
            Why::Package => tr!("{base} 生成的软件包无效。", "the package built from {base} is invalid."), Why::Needs(n) => tr!("未构建 {base}，因为它的依赖 {n} 构建失败。", "didn't build {base}, as its dependency {n} failed to build."), Why::Failed => tr!("构建 {base} 失败。", "failed to build {base}."),
        },
        Fail::Sandbox => tr!("沙盒不可用，请安装 bubblewrap，并确认系统允许普通用户使用命名空间。", "no sandbox available. Install bubblewrap, and make sure that users may create namespaces."),
        Fail::Unsafe(v) => tr!("{} 被 VAUR 判定为不安全。", "{} was rated unsafe by VAUR.", all(v)),
        Fail::Many => tr!("一次最多安装 {} 个 AUR 软件包及其依赖，请分批安装。", "at most {} AUR packages can be installed at once, with their dependencies. Install them in several steps.", simaur::MANY),
        Fail::Changed => tr!("内容与计划不符，已停止。", "something differs from the plan. Stopped."),
        Fail::Files => tr!("软件包中的文件已存在于系统中，无法安装。", "files of the package exist in the system already. It can't be installed."),
        Fail::Root => tr!("未取得 root 权限。", "couldn't get root privileges."),
        Fail::Lost => tr!("以 root 身份运行的部分意外结束。", "the part that runs as root ended unexpectedly."),
        Fail::Locked => tr!("pacman 的数据库已被锁定。如果没有正在运行的 pacman，请删除 /var/lib/pacman/db.lck。", "pacman's database is locked. If no pacman is running, remove /var/lib/pacman/db.lck."),
        Fail::Space => tr!("磁盘空间不足。", "not enough disk space."), Fail::Stopped => tr!("已取消。", "cancelled."), Fail::Other(s) => s.clone(),
    }
}
pub fn told(t: Told) -> Option<String> { match t { Told::Waits => Some(tr!("其他程序正在使用 pacman，正在等待。", "another program is using pacman. Waiting.")), Told::Loads { .. } | Told::Writes => None } }
pub fn odd(l: &simaur::Local, o: &Odd) -> String {
    let name = &l.name;
    match o {
        Odd::Replaces(w) => tr!("{name} 声明替代 {w}，构建文件中没有此声明。", "{name} replaces {w}, which its build files don't say."), Odd::Provides(w) => tr!("{name} 声明提供 {w}，构建文件中没有此声明。", "{name} provides {w}, which its build files don't say."),
        Odd::Version(said) => tr!("{name} 的版本为 {}，与构建文件中的 {said} 不同。", "the version of {name} is {}, which isn't the {said} of its build files.", l.version),
        Odd::Script(_) => tr!("{name} 的安装脚本与构建文件中的不一致。", "the install script of {name} differs from the build files."),
    }
}
fn size(n: u64) -> String { let mut v = n as f64; for u in ["B", "KiB", "MiB"] { if v < 1024.0 { return if u == "B" { format!("{n} B") } else { format!("{v:.1} {u}") }; } v /= 1024.0; } format!("{v:.1} GiB") }
/// In brackets, if there's anything to say.
fn aside(v: &[String]) -> String { let v: Vec<&str> = v.iter().map(String::as_str).filter(|s| !s.is_empty()).collect(); if v.is_empty() { String::new() } else { tr!("（{}）", " ({})", v.join(&tr!("，", ", "))) } }
fn verdict(v: &Verdict) -> String {
    match v { Verdict::Safe { .. } => tr!("VAUR 判定为安全", "rated safe by VAUR"), Verdict::Unsafe { danger, .. } => tr!("VAUR 判定为不安全，危险等级 {danger}/10", "rated unsafe by VAUR, danger {danger}/10"), Verdict::New => tr!("VAUR 尚未审查", "not reviewed by VAUR"), Verdict::Unknown => tr!("无法查询 VAUR 的判定", "VAUR's rating unavailable") }
}
fn why(v: &Verdict) -> Option<&str> { if let Verdict::Unsafe { why, .. } = v { Some(why.as_str()).filter(|w| !w.is_empty()) } else { None } }
pub fn title(s: &str, colour: bool) -> String { if colour { format!("\x1b[1;36m=== {s} ===\x1b[0m") } else { format!("=== {s} ===") } }
/// makepkg's own colours, which it leaves out as it isn't a terminal it writes to: how its lines begin, and what that looks like.
const MARKS: [(&[u8], &str); 4] = [(b"==> ERROR:", "31"), (b"==> WARNING:", "33"), (b"==>", "32"), (b"  ->", "34")];
#[derive(Default)]
pub struct Paint { /** Somewhere in a line, not where it begins. */ within: bool, /** To the end of it. */ bold: bool }
impl Paint {
    pub fn pass(&mut self, b: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(b.len() + 64);
        for l in b.split_inclusive(|c| *c == b'\n') {
            let mut l = l;
            if !self.within && let Some((w, c)) = MARKS.iter().find(|m| l.starts_with(m.0)) {
                out.extend([format!("\x1b[1;{c}m").as_bytes(), w, b"\x1b[0m\x1b[1m"].concat());
                (l, self.bold) = (&l[w.len()..], true);
            }
            self.within = !l.ends_with(b"\n");
            if self.within { out.extend(l); continue; }
            out.extend(&l[..l.len() - 1]);
            if std::mem::take(&mut self.bold) { out.extend(b"\x1b[0m"); }
            out.push(b'\n');
        }
        out
    }
}
pub fn names(v: &[Item]) -> String { v.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(" ") }
/// Those of which that's known.
pub fn current(p: &Plan) -> String { p.current.iter().map(|i| i.name.as_str()).filter(|n| !p.unchecked.iter().any(|u| u == n)).collect::<Vec<_>>().join(" ") }
pub fn unchecked(v: &[String]) -> String { let (n, s) = (v.len(), if v.len() == 1 { "" } else { "s" }); tr!("未能检查 {n} 个已安装的软件包是否有新版本：{}", "{n} installed package{s} couldn't be checked for newer versions: {}", v.join(" ")) }
/// What's built, as lines.
fn parts(p: &Plan) -> String {
    use simaur::For;
    let mut s = String::new();
    for (n, a) in p.aur.iter().enumerate() {
        let what = if a.packages.iter().any(|q| q.1 == For::Asked) { String::new() } else if a.packages.iter().any(|q| q.1 == For::Needed) { tr!("依赖", "dependency") } else { tr!("构建依赖", "build dependency") };
        let names = a.packages.iter().map(|q| q.0.as_str()).collect::<Vec<_>>().join(" ");
        let version = if a.recipe.is_moving() { tr!("最新提交", "latest commit") } else { a.recipe.info.version.clone() };
        s += &format!("  {}. {names} {version}{}\n", n + 1, aside(&[what, if p.vaur { verdict(&a.recipe.verdict) } else { String::new() }]));
        if let Some(w) = why(&a.recipe.verdict) { s += &format!("     {w}\n"); }
    }
    s
}
/// What's to be built, and nothing about what's installed for it.
pub fn build(p: &Plan, colour: bool) -> String {
    let mut s = title(&tr!("构建计划", "To be built"), colour) + "\n" + &parts(p);
    let same = current(p);
    if !same.is_empty() { s += &tr!("已安装，无需更新：{same}\n", "Installed and up to date: {same}\n"); }
    s + &left(p)
}
fn left(p: &Plan) -> String { p.left.iter().map(|(n, why)| tr!("跳过：{n}（{}）\n", "Left out: {n} ({})\n", failed(why).trim_end_matches(['。', '.']))).collect() }
/// The whole plan, as lines.
pub fn plan(p: &Plan, colour: bool) -> String {
    use simaur::For;
    let mut s = title(&tr!("安装计划", "Plan"), colour) + "\n";
    if !p.aur.is_empty() { s += &(tr!("AUR 软件包：\n", "AUR packages:\n") + &parts(p)); }
    let list = |stays: bool| p.repository.iter().filter(|q| (q.why != For::Build) == stays).map(|q| format!("{}-{}", q.item.name, q.item.version)).collect::<Vec<_>>();
    let (stay, go) = (list(true), list(false));
    if !stay.is_empty() { s += &tr!("软件库（{}）：{}\n", "Repositories ({}): {}\n", stay.len(), stay.join("  ")); }
    if !go.is_empty() { s += &tr!("构建依赖，完成后移除（{}）：{}\n", "Build dependencies, removed afterwards ({}): {}\n", go.len(), go.join("  ")); }
    for c in &p.choices { s += &tr!("依赖 {} 由 {} 提供，其他可选软件包：{}\n", "Dependency {} is provided by {}, other packages that provide it: {}\n", c.need, c.from[0].name, c.from[1..].iter().map(|o| o.name.as_str()).collect::<Vec<_>>().join(" ")); }
    for g in &p.remove { s += &if g.automatic { tr!("移除：{}-{}（由 {} 替代）\n", "Removed: {}-{} (replaced by {})\n", g.name, g.version, g.by) } else { tr!("移除：{}-{}（与 {} 冲突）\n", "Removed: {}-{} (in conflict with {})\n", g.name, g.version, g.by) }; }
    if p.download() > 0 { s += &tr!("下载大小：{}\n", "Download size: {}\n", size(p.download())); }
    let same = current(p);
    if !same.is_empty() { s += &tr!("已安装，无需更新：{same}\n", "Installed and up to date: {same}\n"); }
    s += &left(p);
    if !p.mark.is_empty() { s += &if p.asdeps { tr!("保留为依赖：{}\n", "Kept as dependencies: {}\n", names(&p.mark)) } else { tr!("标记为单独指定安装：{}\n", "Marked as explicitly installed: {}\n", names(&p.mark)) }; }
    s
}
pub fn updates(u: &Updates, colour: bool) -> String {
    let mut s = title(&tr!("可更新的 AUR 软件包", "AUR updates"), colour) + "\n";
    let vaur = u.vaur;
    for (n, u) in u.list.iter().enumerate() {
        let new = if u.moving { tr!("最新提交", "latest commit") } else { u.new.clone() };
        let held = if u.ignored { tr!("已在 pacman.conf 中忽略", "ignored in pacman.conf") } else { String::new() };
        s += &format!("  {}. {} {} -> {new}{}\n", n + 1, u.name, u.old, aside(&[held, if vaur { verdict(&u.verdict) } else { String::new() }]));
        if let Some(w) = why(&u.verdict) { s += &format!("     {w}\n"); }
    }
    s
}
pub fn help() -> String {
    if chinese() { include_str!("help.zh").into() } else { include_str!("help.en").into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn which_language() {
        let of = |v: &'static [(&str, &str)]| is_chinese(&|k| v.iter().find(|p| p.0 == k).map_or(String::new(), |p| p.1.into()));
        assert_eq!([of(&[("LANG", "zh_CN.UTF-8")]), of(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "zh_CN:en")]), of(&[("LANG", "zh_TW.UTF-8"), ("LC_ALL", "")])], [true; 3]);
        assert_eq!([of(&[]), of(&[("LANG", "zh_CN.UTF-8"), ("LC_ALL", "C.UTF-8")]), of(&[("LANG", "C.UTF-8"), ("LANGUAGE", "zh_CN")]), of(&[("LANG", "zh_CN.UTF-8"), ("LANGUAGE", "en")])], [false; 4]);
    }
    #[test]
    fn what_makepkg_says() {
        let mut p = Paint::default();
        let all = [&b"==> Making a\n  -> b\nplain ==> c\n==> ERROR: d"[..], b" and e\n", b"==> WARNING: f\n", b"half", b"==> g\n"].map(|b| String::from_utf8(p.pass(b)).unwrap());
        assert_eq!(all.concat(), "\x1b[1;32m==>\x1b[0m\x1b[1m Making a\x1b[0m\n\x1b[1;34m  ->\x1b[0m\x1b[1m b\x1b[0m\nplain ==> c\n\x1b[1;31m==> ERROR:\x1b[0m\x1b[1m d and e\x1b[0m\n\x1b[1;33m==> WARNING:\x1b[0m\x1b[1m f\x1b[0m\nhalf==> g\n");
    }
    #[test]
    fn what_other_programs_get() {
        assert_eq!(json(Fail::Missing(vec!["a\"".into(), "b".into()]).json()).write(), r#"{"format":1,"error":{"kind":"missing","names":["a\"","b"]}}"#);
        assert_eq!(Fail::Build { base: "a".into(), why: Why::Needs("b".into()) }.json().write(), r#"{"kind":"build","names":["a","b"],"why":"needs"}"#);
        assert_eq!(error("usage", &["x"]).write(), r#"{"kind":"usage","names":["x"]}"#);
        assert_eq!([size(12), size(2048), size(5 << 20), size(3 << 30)], ["12 B", "2.0 KiB", "5.0 MiB", "3.0 GiB"]);
    }
}
