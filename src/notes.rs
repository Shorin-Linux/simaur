//! What a recipe made last time, if that was less than it says or than what's there, or if its version doesn't say what it was made from. Otherwise the same would look like something newer again and again, as only building it shows what comes out.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::SystemTime;

use crate::Options;
use crate::check::{is_name, is_version};
use crate::pacman::Local;
use crate::recipe::{is_behind, is_commit};

/// That a package was built and which version that gave.
#[derive(Clone, PartialEq, Debug)]
pub struct Note { pub name: String, /** The version its recipe has. */ pub said: String, /** The one it made. */ pub made: String, /** When that began, in seconds. A project may have changed before it was done. */ pub time: i64, /** When its build says it was made. That's in the package as well, so it can be told whether that is what's installed. */ pub date: i64, /** The commits of the projects it was made from, if its version doesn't say. */ pub from: Vec<String> }
const DAY: i64 = 24 * 60 * 60;
impl Note {
    pub(crate) fn new(name: &str, said: &str, made: &str, time: i64) -> Note { Note { name: name.into(), said: said.into(), made: made.into(), time, date: 0, from: vec![] } }
    /// Remembers it in [`Options::notes`], in the place of what was there about this package. Whoever may write there has to do it.
    pub fn keep(&self, o: &Options) -> io::Result<()> {
        let mut v = read(&o.notes);
        // What was built just now may not be installed yet.
        v.retain(|n| n.name != self.name && (n.time > self.time - DAY || crate::pacman::installed(&n.name).is_some()));
        v.push(self.clone());
        replace(&o.notes, &v.iter().map(|n| format!("{} {} {} {} {} {}\n", n.name, n.said, n.made, n.time, n.date, n.from.join(","))).collect::<String>())
    }
    /// What's known about this one, if that's still of use: the installed one is at least as new.
    pub(crate) fn of(l: &Local, o: &Options) -> Option<Note> { read(&o.notes).into_iter().find(|n| n.name == l.name && !is_behind(&l.version, &n.made)) }
    /// It was less than what's there, so that stayed. `built` is when that was built: somebody may have built it since.
    pub(crate) fn is_behind(&self, l: &Local, built: i64) -> bool { is_behind(&self.made, &l.version) && self.date >= built }
    /// Whether what was built last is known by its commits, and is this one or was less than it.
    pub(crate) fn tells(&self, l: &Local, built: i64) -> bool { !self.from.is_empty() && (self.is_behind(l, built) || self.made == l.version && self.date == built) }
}
/// Puts a file there with that in it, or leaves what's there.
pub(crate) fn replace(p: &Path, text: &str) -> io::Result<()> {
    if let Some(d) = p.parent() { fs::create_dir_all(d)?; }
    let new = p.with_extension(std::process::id().to_string());
    let mut f = fs::File::create(&new)?;
    let r = f.write_all(text.as_bytes()).and_then(|()| f.set_permissions(fs::Permissions::from_mode(0o644))).and_then(|()| fs::rename(&new, p));
    if r.is_err() { fs::remove_file(new).ok(); }
    r
}
pub fn now() -> i64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }
fn read(p: &Path) -> Vec<Note> {
    fs::read_to_string(p).unwrap_or_default().lines().filter_map(|l| {
        let [name, said, made, time, date, from] = l.split(' ').collect::<Vec<_>>()[..] else { return None };
        let from: Vec<String> = from.split(',').filter(|c| !c.is_empty()).map(str::to_owned).collect();
        (is_name(name) && is_version(said) && is_version(made) && from.iter().all(|c| is_commit(c))).then_some(())?;
        Some(Note { name: name.into(), said: said.into(), made: made.into(), time: time.parse().ok()?, date: date.parse().ok()?, from })
    }).collect()
}
/// Whether a recipe of this version makes something newer than what's there, as far as anybody knows.
pub fn is_newer(said: &str, l: &Local, o: &Options) -> bool { is_behind(&l.version, said) && Note::of(l, o).is_none_or(|n| n.said != said) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pacman::tests::l;
    #[test]
    fn what_was_built_before() {
        let t = tempfile::tempdir().unwrap();
        let o = Options { notes: t.path().join("a/made"), ..Options::new(t.path().into()) };
        let a = |v: &str| l("a", v, &[], &[], &[]);
        assert!(is_newer("7-1", &a("1-1"), &o) && !is_newer("1-1", &a("1-1"), &o));
        Note::new("a", "7-1", "1-1", 5).keep(&o).unwrap();
        // It would only give the same once more, until the recipe is another one or what's there is older than that.
        assert!(!is_newer("7-1", &a("1-1"), &o) && !is_newer("7-1", &a("2-1"), &o) && is_newer("7-2", &a("1-1"), &o) && is_newer("7-1", &a("0-1"), &o) && is_newer("7-1", &l("b", "1-1", &[], &[], &[]), &o));
        Note::new("a", "8-1", "2-1", 6).keep(&o).unwrap();
        assert_eq!((read(&o.notes).len(), Note::of(&a("2-1"), &o).unwrap().said), (1, "8-1".into()));
        let c = "a1".repeat(20);
        let n = Note { date: 9, from: vec!["a1".repeat(20)], ..Note::new("a", "2-1", "2-1", 5) };
        assert_eq!([("2-1", 9), ("2-1", 8), ("3-1", 8), ("3-1", 10), ("1-1", 9)].map(|(v, built)| n.tells(&a(v), built)), [true, false, true, false, false]);
        assert!(!Note { from: vec![], ..n }.tells(&a("2-1"), 9));
        fs::write(&o.notes, format!("a 1-1 2-1\n-a 1-1 1-1 5 5 \na 1-1 1-1 x 5 \na 1-1 1-1 5 5 HEAD\n\na 3-1 1-1 5 6 {c},{c}\n")).unwrap();
        let n = Note { name: "a".into(), said: "3-1".into(), made: "1-1".into(), time: 5, date: 6, from: vec![c.clone(), c] };
        assert_eq!(read(&o.notes), std::slice::from_ref(&n));
        // Another of the same run, and one from long ago that isn't there any more.
        let (b, c) = (Note::new("simaur-b", "1-1", "1-1", 6), Note::new("simaur-c", "1-1", "1-1", DAY + 5));
        for n in [&n, &b] { n.keep(&o).unwrap(); }
        assert_eq!(read(&o.notes), [n, b.clone()]);
        c.keep(&o).unwrap();
        assert_eq!(read(&o.notes), [b, c]);
    }
}
