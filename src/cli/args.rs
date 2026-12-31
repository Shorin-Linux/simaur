//! What the command is told.

use std::path::{Path, PathBuf};

use super::words::tr;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What { Install, Plan, Fetch, Build, Updates, Update, AsRoot, Help, Version }
use What::*;

#[derive(PartialEq, Debug)]
pub struct Args { pub what: What, pub names: Vec<String>, /** Where `fetch` puts it, or `--from` has it. */ pub dir: Option<PathBuf>, /** Where `build` puts the packages. */ pub to: Option<PathBuf>, /** The only one of what `--from` has that's to be built. */ pub only: Option<String>, pub id: Option<String>, pub unsafe_too: Vec<String>, pub yes: bool, /** What's installed may go for a new one without anybody being asked. */ pub replace: bool, pub quiet: bool, pub json: bool, pub sandbox: bool, pub asdeps: bool, pub partial: bool, pub history: bool, pub prefer: Vec<String>, pub aur: Option<String>, pub no_vaur: bool, pub keep_sources: bool, pub rebuild: bool, /** Of what `--from` has. */ pub skip: Vec<String>, pub conf: Option<PathBuf>, pub sudo: Vec<String>, pub user: Option<String> }

/// What each command takes. What it's called with otherwise is an error.
const COMMANDS: [(&str, What, &[&str]); 7] = [
    ("install", Install, &["--json", "--replace", "--rebuild", "--skip", "--keep-sources", "--makepkg-conf", "--aur", "--no-vaur", "--from", "--id", "--asdeps", "--keep-going", "--prefer", "--unsafe", "--yes", "--quiet", "--sandbox", "--sudo", "--user"]), ("plan", Plan, &["--rebuild", "--aur", "--no-vaur", "--json", "--history", "--asdeps", "--keep-going", "--prefer", "--sandbox", "--user"]), ("fetch", Fetch, &["--rebuild", "--aur", "--no-vaur", "--json", "--history", "--asdeps", "--keep-going", "--prefer", "--sandbox", "--user"]),
    ("build", Build, &["--json", "--rebuild", "--skip", "--only", "--keep-sources", "--makepkg-conf", "--aur", "--no-vaur", "--from", "--id", "--keep-going", "--prefer", "--unsafe", "--quiet", "--sandbox", "--user"]),
    ("updates", Updates, &["--aur", "--no-vaur", "--json", "--user"]), ("update", Update, &["--json", "--replace", "--keep-sources", "--makepkg-conf", "--aur", "--no-vaur", "--prefer", "--unsafe", "--yes", "--quiet", "--sandbox", "--sudo", "--user"]), ("as-root", AsRoot, &[]),
];
/// What only counts while it's planned, which `--from` finds done.
const PLANS: [&str; 6] = ["--rebuild", "--asdeps", "--keep-going", "--prefer", "--aur", "--no-vaur"];
const SHORT: [(char, &str); 5] = [('y', "--yes"), ('k', "--keep-going"), ('q', "--quiet"), ('h', "--help"), ('V', "--version")];
const VALUED: [&str; 10] = ["--skip", "--only", "--makepkg-conf", "--aur", "--prefer", "--from", "--id", "--unsafe", "--sudo", "--user"];

/// Or what's wrong with it.
pub fn read(v: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut a, mut words, mut given) = (Args { what: Help, names: vec![], dir: None, to: None, only: None, id: None, unsafe_too: vec![], yes: false, replace: false, quiet: false, json: false, sandbox: false, asdeps: false, partial: false, history: false, prefer: vec![], aur: None, no_vaur: false, keep_sources: false, rebuild: false, skip: vec![], conf: None, sudo: vec!["sudo".into()], user: None }, vec![], vec![]);
    let (mut v, mut over) = (v, false);
    while let Some(w) = v.next() {
        if over || w == "-" || !w.starts_with('-') { words.push(w); continue; }
        if w == "--" { over = true; continue; }
        let mut options = vec![];
        if w.starts_with("--") { options.push(w.split_once('=').map_or((w.clone(), None), |(k, v)| (k.into(), Some(v.to_owned())))); }
        else { for c in w[1..].chars() { options.push((SHORT.iter().find(|s| s.0 == c).map_or_else(|| format!("-{c}"), |s| s.1.into()), None)); } }
        for (k, value) in options {
            let value = if VALUED.contains(&&*k) { value.or_else(|| v.next()).filter(|v| !v.is_empty()).ok_or_else(|| tr!("选项 {k} 缺少参数。", "option {k} needs a value."))? } else if value.is_some() { return Err(tr!("选项 {k} 不接受参数。", "option {k} takes no value.")) } else { String::new() };
            match &*k {
                "--from" => a.dir = Some(value.into()), "--id" => a.id = Some(value), "--unsafe" => a.unsafe_too.push(value), "--prefer" => a.prefer.push(value), "--aur" => a.aur = Some(value.trim_end_matches('/').into()), "--no-vaur" => a.no_vaur = true, "--sudo" => a.sudo = value.split_whitespace().map(str::to_owned).collect(), "--user" => a.user = Some(value),
                "--yes" => a.yes = true, "--replace" => a.replace = true, "--quiet" => a.quiet = true, "--json" => a.json = true, "--sandbox" => a.sandbox = true, "--asdeps" => a.asdeps = true, "--keep-going" => a.partial = true, "--history" => a.history = true, "--keep-sources" => a.keep_sources = true, "--rebuild" => a.rebuild = true, "--skip" => a.skip.push(value), "--only" => a.only = Some(value), "--makepkg-conf" => a.conf = Some(value.into()),
                "--help" => return Ok(Args { what: Help, ..a }), "--version" => return Ok(Args { what: Version, ..a }),
                _ => return Err(tr!("未知选项 {k}。", "unknown option {k}.")),
            }
            given.push(k);
        }
    }
    let mut words = words.into_iter();
    let Some(c) = words.next() else { return Err(tr!("未指定命令。", "no command given.")) };
    let Some((name, what, takes)) = COMMANDS.into_iter().find(|k| k.0 == c) else { return Err(tr!("未知命令 {c}。", "unknown command {c}.")) };
    if let Some(k) = given.iter().find(|k| !takes.contains(&&***k)) { return Err(tr!("命令 {name} 不支持选项 {k}。", "{name} has no option {k}.")); }
    (a.what, a.names) = (what, words.collect());
    if what == Fetch { a.dir = a.names.pop().map(Into::into); }
    if what == Build { a.to = Some(a.names.pop().ok_or_else(|| tr!("请指定保存软件包的目录。", "name a folder for the packages."))?.into()); }
    let from = matches!(what, Install | Build) && a.dir.is_some();
    if a.sudo.is_empty() { return Err(tr!("选项 --sudo 缺少参数。", "option --sudo needs a value.")); }
    if a.id.is_some() && !from { return Err(tr!("选项 --id 需要与 --from 一起使用。", "option --id needs --from.")); }
    if !a.skip.is_empty() && !from { return Err(tr!("选项 --skip 需要与 --from 一起使用。", "option --skip needs --from.")); }
    if a.only.is_some() && !from { return Err(tr!("选项 --only 需要与 --from 一起使用。", "option --only needs --from.")); }
    if a.aur.as_ref().is_some_and(|u| !simaur::is_address(u)) { return Err(tr!("AUR 的地址无效，它必须以 https:// 开头。", "that's no address of an AUR. It has to begin with https://.")); }
    if a.history && !a.json { return Err(tr!("选项 --history 需要与 --json 一起使用。", "option --history needs --json.")); }
    if let Some(k) = given.iter().find(|k| from && PLANS.contains(&&***k)) { return Err(tr!("选项 {k} 不能与 --from 一起使用。", "option {k} can't be used with --from.")); }
    if from || matches!(what, Updates | Update | AsRoot) { if !a.names.is_empty() { return Err(tr!("此时不能指定软件包。", "no packages can be named here.")); } }
    else if a.names.is_empty() { return Err(if matches!(what, Fetch | Build) { tr!("请指定软件包和目录。", "name the packages and a folder.") } else { tr!("未指定软件包。", "no packages given.") }); }
    // Whoever this becomes may be somewhere else.
    for d in [&mut a.dir, &mut a.to, &mut a.conf].into_iter().flatten() { *d = std::path::absolute(&*d).unwrap_or_else(|_| Path::new("/").join(&*d)); }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn of(s: &str) -> Result<Args, String> { read(s.split_whitespace().map(str::to_owned)) }
    #[test]
    fn what_it_is_told() {
        let a = of("install -yq a --unsafe b --unsafe=c b -- -c").unwrap();
        assert_eq!((a.what, a.yes, a.quiet, a.json, a.names.join(" "), a.unsafe_too.join(" ")), (Install, true, true, false, "a b -c".into(), "b c".into()));
        let a = of("fetch a b --json /tmp/x").unwrap();
        assert_eq!((a.what, a.names.len(), a.dir), (Fetch, 2, Some("/tmp/x".into())));
        let a = of("build a b /x --rebuild").unwrap();
        assert_eq!((a.what, a.names.join(" "), a.dir, a.to), (Build, "a b".into(), None, Some("/x".into())));
        let a = of("build --from /x --only b --skip a /y").unwrap();
        assert_eq!((a.names.len(), a.dir, a.to, a.only), (0, Some("/x".into()), Some("/y".into()), Some("b".into())));
        assert!(of("fetch a x").unwrap().dir.unwrap().is_absolute());
        let a = of("--from=/x install --id 12").unwrap();
        assert_eq!((a.dir, a.id, a.names.len()), (Some("/x".into()), Some("12".into()), 0));
        assert_eq!((of("install --help").unwrap().what, of("-V").unwrap().what, of("update").unwrap().what), (Help, Version, Update));
        for no in ["", "remove a", "install", "install --history --json a", "install --id 1 a", "install --from /x a", "install --from /x --asdeps", "plan --history a", "plan --keep-sources a", "install --skip b a", "install --rebuild --from /x", "update --rebuild", "plan --makepkg-conf /x a", "plan --aur http://a.org a", "install --aur https://a.org --from /x", "update --asdeps", "install --from", "install --unsafe", "install --yes=1 a", "install -x a", "install --what a", "fetch a", "fetch", "build", "build /x", "build --from /x", "build --from /x a /y", "build --only a a /x", "build --yes a /x", "build --rebuild --from /x /y", "install --only a --from /x", "plan", "plan --yes a", "plan --replace a", "updates a", "update a", "as-root --yes", "as-root a", "-y"] { assert!(of(no).is_err(), "{no}"); }
        assert!(read(["install", "--sudo", " ", "a"].map(str::to_owned).into_iter()).is_err());
    }
}
