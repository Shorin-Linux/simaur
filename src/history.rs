//! What a recipe was before, for whoever looks through it. It's only fetched for those who want it.

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::info::Info;
use crate::json::Json;
use crate::pacman::{self, clean, noted};
use crate::process::begins;
use crate::recipe::{git, is_commit};

/// As much is read of the list of all changes and of what the recipe said at each, and as many of them are handed out.
const PAST: usize = 2 << 20;
const INFOS: usize = 8 << 20;
const CHANGES: usize = 1000;
/// As many of the last ones come with all they've changed, and as much of that.
const LAST: &str = "3";
const DIFF: usize = 48 << 10;
const HERE: Duration = Duration::from_secs(20);
const PLAIN: [&str; 3] = ["--no-color", "--no-ext-diff", "--no-textconv"];

#[derive(Clone, PartialEq, Debug)]
pub struct Change { pub id: String, /** In seconds since 1970, as its author says. */ pub time: i64, pub name: String, pub mail: String, pub subject: String }
/// What's different from what's installed.
#[derive(Clone, PartialEq, Debug)]
pub struct Since { pub version: String, /** The recipe had that version then. Otherwise it's only the last state before that was built. */ pub sure: bool, pub diff: String, /** There's more than that. */ pub cut: bool }
#[derive(Clone, PartialEq, Debug)]
pub struct History { /** How many changes there are. */ pub count: usize, /** The last ones first, and not all if there are very many. */ pub changes: Vec<Change>, /** The last few, with what each has changed. */ pub recent: String, /** None if nothing of it is installed, if nothing has changed, or if it can't be told. */ pub since: Option<Since> }
impl History {
    /// Of the repository in that folder, up to one state.
    pub fn read(d: &Path, at: &str, info: &Info, stop: &AtomicBool) -> History {
        let all = changes(d, at, stop);
        let recent = begins(git(d, &["log", "--no-show-signature", "-n", LAST, "-p"]).args(PLAIN).args(["--format=commit %H%nAuthor: %an <%ae>%nDate: %aI%n%n    %s%n", at, "--"]), stop, HERE, DIFF);
        let since = info.packages().find_map(|n| Some((n, pacman::installed(n)?))).and_then(|(n, v)| since(d, at, &all, &v, noted(n, &v, "BUILDDATE").and_then(|t| t.parse().ok()).unwrap_or(0), stop));
        History { count: all.len(), recent: String::from_utf8_lossy(&recent).into_owned(), since, changes: all.into_iter().take(CHANGES).collect() }
    }
    pub fn json(&self) -> Json {
        let changes: Vec<Json> = self.changes.iter().map(|c| [("id", (&c.id).into()), ("time", Json::Number(c.time as f64)), ("name", (&c.name).into()), ("mail", (&c.mail).into()), ("subject", (&c.subject).into())].into()).collect();
        let since = self.since.as_ref().map_or(Json::Null, |s| [("version", (&s.version).into()), ("sure", s.sure.into()), ("diff", (&s.diff).into()), ("cut", s.cut.into())].into());
        [("count", (self.count as u64).into()), ("changes", changes.into()), ("recent", (&self.recent).into()), ("since", since)].into()
    }
}
fn changes(d: &Path, at: &str, stop: &AtomicBool) -> Vec<Change> {
    let b = begins(&mut git(d, &["log", "--no-show-signature", "-z", "--format=%H%x09%at%x09%ae%x09%an%x09%s", at, "--"]), stop, HERE, PAST);
    String::from_utf8_lossy(&b).split('\0').filter_map(|l| { let mut v = l.splitn(5, '\t').map(clean); Some(Change { id: v.next().filter(|i| is_commit(i))?, time: v.next()?.parse().ok()?, mail: v.next()?, name: v.next()?, subject: v.next()? }) }).collect()
}
fn since(d: &Path, at: &str, all: &[Change], version: &str, built: i64, stop: &AtomicBool) -> Option<Since> {
    // The first change of those that have that version, as any one of them may be what was built.
    let v = versions(d, all, stop).unwrap_or_default();
    let first = v.iter().position(|v| v.as_deref() == Some(version)).map(|a| a + v[a..].iter().take_while(|v| v.as_deref() == Some(version)).count() - 1);
    let from = first.or_else(|| all.iter().position(|c| c.time <= built))?;
    let b = begins(git(d, &["diff"]).args(PLAIN).args([&all[from].id, at, "--"]), stop, HERE, DIFF);
    (!b.is_empty()).then(|| Since { version: version.into(), sure: first.is_some(), cut: b.len() == DIFF, diff: String::from_utf8_lossy(&b).into_owned() })
}
/// Which version each of these states says it has.
fn versions(d: &Path, all: &[Change], stop: &AtomicBool) -> Option<Vec<Option<String>>> {
    let list = d.join("states");
    fs::write(&list, all.iter().take(CHANGES).map(|c| format!("{}:.SRCINFO\n", c.id)).collect::<String>()).ok()?;
    let b = begins(git(d, &["cat-file", "--batch"]).stdin(fs::File::open(&list).ok()?), stop, HERE, INFOS);
    let (mut rest, mut out) = (&b[..], vec![]);
    while let Some(i) = rest.iter().position(|b| *b == b'\n') {
        let head = String::from_utf8_lossy(&rest[..i]).into_owned();
        rest = &rest[i + 1..];
        let Some(n) = head.rsplit_once(" blob ").and_then(|h| h.1.parse::<usize>().ok()) else { out.push(None); continue };
        let Some(s) = rest.get(..n) else { break };
        out.push(Info::read(&String::from_utf8_lossy(s)).map(|i| i.version));
        rest = rest.get(n + 1..).unwrap_or(&[]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    /// The version it says it has counts, and if none does then when it was built.
    #[test]
    fn what_has_changed_since() {
        let (t, stop) = (tempfile::tempdir().unwrap(), AtomicBool::new(false));
        let (w, d) = (t.path().join("w"), t.path().join("r.git"));
        fs::create_dir(&w).unwrap();
        let mut all = "git init -q .".to_owned();
        for (n, (v, line)) in [("1", "one"), ("2", "two"), ("2", "three"), ("3", "four"), ("4", "five")].iter().enumerate() { let t = 1_000_000_000 + n * 1_000_000; all += &format!(" && printf 'pkgbase = a\\n\\tpkgver = {v}\\n\\tpkgrel = 1\\n\\npkgname = a\\n' > .SRCINFO && echo {line} >> PKGBUILD && git add -A && GIT_AUTHOR_DATE='{t} +0000' GIT_COMMITTER_DATE='{t} +0000' git -c user.name=x -c user.email=x@x commit -qm {line}"); }
        let o = Command::new("sh").args(["-ec", &(all + " && git clone -q --bare . ../r.git")]).current_dir(&w).env("HOME", t.path()).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let h = History::read(&d, "HEAD", &Info::read("pkgbase = a-b\npkgver = 1\npkgrel = 1\npkgname = no-such-package-here").unwrap(), &stop);
        assert_eq!((h.count, h.changes[0].subject.as_str(), h.changes[4].time, h.recent.matches("\ncommit ").count(), h.recent.contains("+three"), h.recent.contains("+two"), h.since.is_none()), (5, "five", 1_000_000_000, 2, true, false, true));
        let of = |v: &str, built: i64| since(&d, "HEAD", &h.changes, v, built, &stop).map(|s| (s.sure, s.cut, s.diff.lines().filter(|l| l.starts_with('+') && !l.contains("pkg") && !l.starts_with("+++")).map(|l| l[1..].to_owned()).collect::<Vec<_>>().join(" ")));
        assert_eq!((of("3-1", 0), of("2-1", 0), of("1-1", 0)), (Some((true, false, "five".into())), Some((true, false, "three four five".into())), Some((true, false, "two three four five".into()))));
        // It's what's there already, or nobody knows what it was.
        assert_eq!((of("4-1", 0), of("9-1", 5), of("9-1", h.changes[2].time + 5), of("9-1", i64::MAX)), (None, None, Some((false, false, "four five".into())), None));
    }
}
