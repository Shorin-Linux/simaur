//! Asking pacman, as whoever we are: what's installed, what the repositories have, and what would happen. Nothing here changes anything.

use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::Fail;
use crate::check::{Item, is_name};
use crate::process::command;
use crate::versions::{fits, wish};

const LOCAL: &str = "/var/lib/pacman/local";
const SYNC: &str = "/var/lib/pacman/sync";
const PACMAN: &str = "/usr/bin/pacman";

/// A package that's installed, or as it would be.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local { pub name: String, pub version: String, pub conflicts: Vec<String>, pub provides: Vec<String>, pub depends: Vec<String> }
impl Local { pub fn serves(&self, dep: &str) -> bool { fits(&self.name, &self.version, &self.provides, dep) } }

/// Everything installed. pacman takes ten times as long to say it.
pub fn locals() -> Vec<Local> { std::fs::read_dir(LOCAL).into_iter().flatten().flatten().filter_map(|e| local(&std::fs::read_to_string(e.path().join("desc")).ok()?)).collect() }
fn local(s: &str) -> Option<Local> {
    let (mut l, mut part) = (Local::default(), "");
    for s in s.lines() {
        if s.starts_with('%') && s.ends_with('%') { part = s; continue; }
        if s.is_empty() { continue; }
        match part { "%NAME%" => l.name = s.into(), "%VERSION%" => l.version = s.into(), "%CONFLICTS%" => l.conflicts.push(s.into()), "%PROVIDES%" => l.provides.push(s.into()), "%DEPENDS%" => l.depends.push(s.into()), _ => {} }
    }
    (!l.name.is_empty()).then_some(l)
}
/// The version of an installed one, by how its folder is called.
pub fn installed(name: &str) -> Option<String> { std::fs::read_dir(LOCAL).into_iter().flatten().flatten().find_map(|e| Some(e.file_name().to_str()?.strip_prefix(name)?.strip_prefix('-').filter(|v| v.bytes().filter(|b| *b == b'-').count() == 1)?.to_owned())) }
/// What pacman has noted about an installed one, under a name like `BUILDDATE`.
pub fn noted(name: &str, version: &str, what: &str) -> Option<String> {
    let s = std::fs::read_to_string(Path::new(LOCAL).join(format!("{name}-{version}")).join("desc")).ok()?;
    s.lines().skip_while(|x| x.strip_prefix('%').and_then(|x| x.strip_suffix('%')) != Some(what)).nth(1).filter(|v| !v.is_empty()).map(str::to_owned)
}

/// Whether it's only there because something else needs it, or needed it once.
pub fn is_for_others(l: &Local) -> bool { noted(&l.name, &l.version, "REASON").as_deref() == Some("1") }

/// From pacman's own words, in English.
fn failed(out: &str) -> Fail {
    let has = |s: &str| out.contains(s);
    // There's never been one, so nothing's to be found in it.
    if has("database file for") || has("could not find database") { return Fail::Outdated(vec![]); }
    if let Some(l) = out.lines().find_map(|l| l.split_once("target not found: ").or(l.split_once("unable to satisfy dependency '")).or(l.split_once("cannot resolve \""))) {
        let by = l.1.rsplit_once(" of \"").map(|b| b.1.trim_end_matches('"')).or(l.1.rsplit_once("required by ").map(|b| b.1)).unwrap_or("");
        return Fail::Needs { what: clean(l.1.split(['\'', '"', ',', ' ']).next().unwrap_or("")), by: clean(by.trim()) };
    }
    // ":: installing x (2-1) breaks dependency 'x=1' required by y"
    let mut v: Vec<String> = out.lines().filter(|l| l.contains(" breaks dependency '")).filter_map(|l| Some(clean(l.rsplit_once(" required by ")?.1.trim()))).collect();
    v.sort();
    v.dedup();
    if !v.is_empty() { return Fail::Breaks { broken: v, gone: vec![] }; }
    let l = out.lines().rfind(|l| l.starts_with("error:")).or_else(|| out.lines().rfind(|l| !l.trim().is_empty())).unwrap_or("");
    Fail::Other(clean(l.trim_start_matches("error:")))
}
/// Without what a terminal would do more with than show it, and without what turns the words around.
pub fn clean(s: &str) -> String { s.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')).collect::<String>().trim().to_owned() }

fn said(args: &[&str], more: &[String]) -> Result<String, String> {
    let mut c: Command = command(PACMAN);
    let o = c.args(args).arg("--").args(more).output().map_err(|e| e.to_string())?;
    let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if o.status.success() { Ok(out.into_owned()) } else { Err(format!("{out}\n{err}")) }
}

/// A package from a repository that would be installed: which one, how much of it has to be downloaded, and as what it would be there.
#[derive(Clone, Debug, PartialEq)]
pub struct Far { pub item: Item, pub size: u64, pub file: String, pub local: Local, /** Whose place it takes when the system is updated. */ pub replaces: Vec<String> }
/// What `pacman -S` would install for these, each as `name`, `repo/name` or what something else needs.
pub fn plan(targets: &[String]) -> Result<Vec<Far>, Fail> { if targets.is_empty() { Ok(vec![]) } else { plan_by("-Sp", targets) } }
/// The same for files, with `-Up`.
pub fn plan_by(how: &str, what: &[String]) -> Result<Vec<Far>, Fail> { planned(&said(&[how, "--print-format", "%r|%n|%v|%s|%f|%H|%P|%D|%R"], what).map_err(|e| failed(&e))?).ok_or_else(|| Fail::Other(format!("pacman {how}"))) }
fn planned(s: &str) -> Option<Vec<Far>> {
    s.lines().filter(|l| l.contains('|')).map(|l| {
        let [repo, name, version, size, file, conflicts, provides, depends, replaces] = l.split('|').collect::<Vec<_>>()[..] else { return None };
        let words = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let item = Item::read(&format!("{repo} {name} {version}"))?;
        Some(Far { size: size.parse().unwrap_or(0), file: file.into(), local: Local { name: name.into(), version: version.into(), conflicts: words(conflicts), provides: words(provides), depends: words(depends) }, replaces: words(replaces), item })
    }).collect()
}
/// Which needs a repository serves, by the name of a package or a group's as well, and which none does.
pub struct Served { pub some: Vec<String>, pub none: Vec<String>, /** Those of the first that are only a group's name. It only shows if there are none of the others. */ pub groups: Option<Vec<String>> }
pub fn serve(needs: &[String]) -> Result<Served, Fail> {
    if needs.is_empty() { return Ok(Served { some: vec![], none: vec![], groups: Some(vec![]) }); }
    let e = match said(&["-Sddp", "--print-format", "%n|%v|%P"], needs) { Ok(s) => return Ok(Served { some: needs.to_vec(), none: vec![], groups: Some(unserved(&s, needs)) }), Err(e) => e };
    // It names all of those at once.
    let gone: Vec<&str> = e.lines().filter_map(|l| l.split_once("target not found: ")).map(|x| x.1.trim()).collect();
    if gone.is_empty() { return Err(failed(&e)); }
    let (some, none) = needs.iter().cloned().partition(|d| !gone.contains(&d.as_str()));
    Ok(Served { some, none, groups: None })
}
/// What none of these packages is or provides, which pacman lists one per line.
fn unserved(s: &str, needs: &[String]) -> Vec<String> {
    let v: Vec<Local> = s.lines().filter_map(|l| { let mut w = l.split('|'); Some(Local { name: w.next()?.into(), version: w.next()?.into(), provides: w.next()?.split_whitespace().map(str::to_owned).collect(), ..Default::default() }) }).collect();
    needs.iter().filter(|d| !v.iter().any(|l| l.serves(d))).cloned().collect()
}
/// All packages in the repositories that provide something, each with its repository, in pacman's order. pacman itself would only say it for one name after the other, and takes longer for that.
pub fn providers() -> Vec<(String, Local)> {
    let repos = setting("--repo-list");
    let read = |r: &String| {
        let Ok(mut c) = command("/usr/bin/bsdtar").args(["-xOf", &format!("{SYNC}/{r}.db"), "*/desc"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return vec![] };
        let v = c.stdout.take().map(|o| provided(BufReader::new(o))).unwrap_or_default();
        c.wait().ok();
        v
    };
    std::thread::scope(|s| repos.iter().map(|r| (r, s.spawn(|| read(r)))).collect::<Vec<_>>().into_iter().flat_map(|(r, t)| t.join().unwrap_or_default().into_iter().map(|l| (r.clone(), l))).collect())
}
/// Reads one after the other, as all of them at once would take a lot of memory.
fn provided(mut r: impl BufRead) -> Vec<Local> {
    let (mut v, mut one, mut line) = (vec![], String::new(), vec![]);
    loop {
        line.clear();
        let n = r.read_until(b'\n', &mut line).unwrap_or(0);
        if n > 0 && line != b"%FILENAME%\n" { one += &String::from_utf8_lossy(&line); continue; }
        if one.contains("\n%PROVIDES%\n") { v.extend(local(&one).filter(|l| is_name(&l.name))); }
        one.clear();
        if n == 0 { return v; }
    }
}
/// Whether pacman has fetched the lists of all repositories at least once. It doesn't say so when it only plans.
pub fn has_lists() -> bool { let v = setting("--repo-list"); v.iter().all(|r| Path::new(SYNC).join(format!("{r}.db")).exists()) }
/// Which of these a repository has, by just this name.
pub fn there(names: &[String]) -> Result<Vec<String>, Fail> {
    let names: Vec<&String> = names.iter().filter(|n| is_name(n)).collect();
    if names.is_empty() { return Ok(vec![]); }
    // It's also an error if some aren't there.
    let o = command(PACMAN).args(["-Si", "--"]).args(names).output()?;
    Ok(String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split_once(" : ")).filter(|(k, _)| k.trim() == "Name").map(|(_, n)| n.to_owned()).collect())
}
/// What belongs to these groups, each with its group.
pub fn groups(names: &[String]) -> Vec<(String, String)> {
    let names: Vec<&String> = names.iter().filter(|n| is_name(n)).collect();
    if names.is_empty() { return vec![]; }
    let mut c = command(PACMAN);
    c.args(["-Sg", "--"]).args(names).stderr(Stdio::null());
    // It's also an error if some aren't there.
    c.output().map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split_once(' ')).filter(|(_, n)| is_name(n)).map(|(g, n)| (g.to_owned(), n.to_owned())).collect()).unwrap_or_default()
}
/// What's installed that no repository has. pacman takes four times as long to say it, as it reads all about all of them.
pub fn foreign() -> Vec<String> {
    let Some(there) = in_repositories() else { return said(&["-Qmq"], &[]).unwrap_or_default().lines().map(str::to_owned).collect() };
    std::fs::read_dir(LOCAL).into_iter().flatten().flatten().filter_map(|e| named(e.file_name().to_str()?).map(str::to_owned)).filter(|n| !there.contains(n)).collect()
}
/// The names of all packages in the repositories, if all of their lists can be read.
fn in_repositories() -> Option<HashSet<String>> {
    let repos = setting("--repo-list");
    let read = |r: &String| {
        let o = command("/usr/bin/bsdtar").arg("-tf").arg(format!("{SYNC}/{r}.db")).output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| named(l.split('/').next()?).map(str::to_owned)).collect::<Vec<_>>())
    };
    std::thread::scope(|s| repos.iter().map(|r| s.spawn(|| read(r))).collect::<Vec<_>>().into_iter().map(|t| t.join().ok()?).collect::<Option<Vec<_>>>()).filter(|v| !v.is_empty()).map(|v| v.into_iter().flatten().collect())
}
/// The name in what a package's folder is called.
fn named(folder: &str) -> Option<&str> { folder.rsplitn(3, '-').nth(2).filter(|n| !n.is_empty()) }
/// Whether the user holds this one back.
pub fn is_ignored(patterns: &[String], name: &str) -> bool {
    let c = |s: &str| std::ffi::CString::new(s).unwrap_or_default();
    // SAFETY: two texts that end where they should.
    patterns.iter().any(|p| unsafe { libc::fnmatch(c(p).as_ptr(), c(name).as_ptr(), 0) } == 0)
}
/// One of pacman's settings, which may have several values.
pub fn setting(name: &str) -> Vec<String> { command("/usr/bin/pacman-conf").arg(name).output().map(|o| String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect()).unwrap_or_default() }

/// Whether two of them can't be there together.
pub fn is_against(a: &Local, b: &Local) -> bool { let hit = |a: &Local, b: &Local| a.conflicts.iter().any(|c| b.serves(c)); a.name != b.name && (hit(a, b) || hit(b, a)) }
/// Which installed packages the new ones can't be together with, each with one of those.
pub fn conflicts(new: &[Local], locals: &[Local]) -> Vec<(Local, String)> {
    // Those that are replaced by another version of themselves don't count.
    let mut v: Vec<(Local, String)> = locals.iter().filter(|l| !new.iter().any(|n| n.name == l.name)).filter_map(|l| Some((l.clone(), new.iter().find(|n| is_against(n, l))?.name.clone()))).collect();
    v.sort_by(|a, b| a.0.name.cmp(&b.0.name));
    v
}
/// Which installed packages wouldn't work any more with the new ones there and those others gone.
pub fn broken(new: &[Local], gone: &[Local], locals: &[Local]) -> Vec<String> {
    let goes = |l: &Local| gone.iter().chain(new).any(|g| g.name == l.name);
    let (old, stay): (Vec<&Local>, Vec<&Local>) = locals.iter().partition(|l| goes(l));
    let mut v: Vec<String> = stay.iter().filter(|l| l.depends.iter().any(|d| old.iter().any(|o| o.serves(d)) && !new.iter().any(|n| n.serves(d)) && !stay.iter().any(|s| s.serves(d)))).map(|l| l.name.clone()).collect();
    v.sort();
    v
}
/// Without what goes with a need besides its name and version.
pub fn is_need(d: &str) -> bool { is_name(wish(d).0) && d.bytes().all(|b| b.is_ascii_graphic()) }

#[cfg(test)]
pub mod tests {
    use super::*;
    pub fn l(name: &str, version: &str, conflicts: &[&str], provides: &[&str], depends: &[&str]) -> Local { let v = |s: &[&str]| s.iter().map(|s| s.to_string()).collect(); Local { name: name.into(), version: version.into(), conflicts: v(conflicts), provides: v(provides), depends: v(depends) } }

    #[test]
    fn reads_what_is_installed() {
        let s = "%NAME%\nwechat-appimage\n\n%VERSION%\n4.1.13-8\n\n%DEPENDS%\nfuse2\n\n%CONFLICTS%\nwechat\nwechat-bin\n\n%PROVIDES%\nwechat\n\n";
        assert_eq!(local(s).unwrap(), l("wechat-appimage", "4.1.13-8", &["wechat", "wechat-bin"], &["wechat"], &["fuse2"]));
        assert_eq!(local(""), None);
    }
    #[test]
    fn who_provides_something() {
        let one = |n: &str, more: &str| format!("%FILENAME%\n{n}.zst\n\n%NAME%\n{n}\n\n%VERSION%\n1-1\n\n{more}");
        let s = one("a", "%PROVIDES%\ncron\nx=2\n\n") + &one("b", "%DESC%\nx\n\n") + &one("-c", "%PROVIDES%\ncron\n") + &one("d", "%PROVIDES%\ncron=3\n");
        assert_eq!(provided(s.as_bytes()), [l("a", "1-1", &[], &["cron", "x=2"], &[]), l("d", "1-1", &[], &["cron=3"], &[])]);
    }
    #[test]
    fn a_group_serves_nothing() {
        let needs = ["o-grp", "a", "sh", "lib.so=1", "b>=2", "b<2"].map(str::to_owned);
        assert_eq!(unserved("a|1-1|\nbash|5-1|sh\nc|1-1|lib.so=1-64 lib.so=1\nb|2-1|\n", &needs), ["o-grp", "b<2"]);
        assert_eq!((named("gtk-doc-1:1.2-3"), named("a-1-1"), named("a-1"), named("")), (Some("gtk-doc"), Some("a"), None, None));
    }
    /// By pacman's own word.
    #[test]
    #[ignore = "needs pacman's lists"]
    fn what_no_repository_has() {
        let sorted = |mut v: Vec<String>| { v.sort(); v };
        let v = sorted(foreign());
        assert!(in_repositories().is_some_and(|r| r.len() > 1000 && r.contains("pacman")));
        assert_eq!(v, sorted(said(&["-Qmq"], &[]).unwrap_or_default().lines().map(str::to_owned).collect()));
    }
    #[test]
    fn plans() {
        let have = [l("nss", "3.1-1", &[], &[], &[]), l("pulseaudio", "17-1", &[], &[], &[]), l("jack", "1-1", &["pipewire-pulse"], &[], &[]), l("simv", "0.1-1", &["simv"], &["simv"], &[])];
        let p = planned("extra|nss|3.2-1|1000|nss.zst|||glibc  zlib>=1|\nextra|pipewire-pulse|1:1.6-1|500|p.zst|pulseaudio|pulse-native-provider||pulseaudio  pulseaudio-x<2\n").unwrap();
        assert_eq!((p.len(), p[0].size, p[0].local.depends.len(), p[0].replaces.len(), p[1].replaces.len()), (2, 1000, 2, 0, 2));
        let new: Vec<Local> = p.into_iter().map(|p| p.local).collect();
        assert_eq!(conflicts(&new, &have).into_iter().map(|c| (c.0.name, c.1)).collect::<Vec<_>>(), [("jack".to_owned(), "pipewire-pulse".to_owned()), ("pulseaudio".into(), "pipewire-pulse".into())]);
        assert_eq!((planned("extra|a b|1|1|f||||\n"), planned("")), (None, Some(vec![])));
    }
    #[test]
    fn what_would_not_work_any_more() {
        let have = [l("lib", "1-1", &[], &["lib.so=1"], &[]), l("app", "1-1", &[], &[], &["lib.so=1"]), l("tool", "1-1", &[], &[], &["lib"]), l("other", "1-1", &[], &[], &["nothing"])];
        assert_eq!(broken(&[l("lib-git", "2-1", &["lib"], &["lib"], &[])], &have[..1], &have), ["app"]);
        assert_eq!(broken(&[l("lib", "2-1", &[], &["lib.so=2"], &[])], &[], &have), ["app"]);
        assert!(broken(&[l("lib-git", "2-1", &["lib"], &["lib", "lib.so=1"], &[])], &have[..1], &have).is_empty());
    }
    #[test]
    fn says_what_is_wrong() {
        let needs = |a: &str, b: &str| Fail::Needs { what: a.into(), by: b.into() };
        for (s, t) in [
            ("warning: cannot resolve \"gtkmm>=2\", a dependency of \"b\"\nerror: failed to prepare transaction (could not satisfy dependencies)", needs("gtkmm>=2", "b")),
            (":: unable to satisfy dependency 'glibc<2' required by old1\nerror: failed to prepare transaction (could not satisfy dependencies)", needs("glibc<2", "old1")),
            ("error: target not found: nosuch", needs("nosuch", "")),
            ("warning: database file for 'core' does not exist (use '-Sy' to download)\nerror: target not found: gtk3", Fail::Outdated(vec![])),
            (":: installing x (2-1) breaks dependency 'x=1' required by y\n:: installing x (2-1) breaks dependency 'x<2' required by b\nerror: failed to prepare transaction (could not satisfy dependencies)", Fail::Breaks { broken: vec!["b".into(), "y".into()], gone: vec![] }),
            ("error: what is\u{1b}[2J this", Fail::Other("what is[2J this".into())),
        ] { assert_eq!(failed(s), t, "{s}"); }
        assert!(is_ignored(&["linux*".into(), "b".into()], "linux-zen") && !is_ignored(&["linux".into()], "linux-zen"));
        assert!(is_need("libstdc++.so=6-64") && !is_need("--root=/") && !is_need("a b") && !is_need("a\u{1b}"));
    }
}
