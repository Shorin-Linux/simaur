//! Installs packages from the AUR, step by step: [`plan`] works out all that's to be installed and fetches the recipes, [`Plan::build`] builds them, and [`Root::run`] has pacman install something. In between it's the caller's to decide.
//!
//! Nothing in here asks anybody anything or says anything to them, and nothing of a recipe runs before [`Plan::build`].

mod build;
mod check;
mod door;
mod fresh;
mod history;
mod info;
mod jail;
mod json;
mod notes;
mod origins;
mod pacman;
mod plan;
mod process;
mod recipe;
mod root;
mod shelf;
mod vaur;
mod versions;
mod web;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use vaur::Patience;

pub use build::{Built, Odd, Step, Why, does_more};
pub use check::Item;
pub use fresh::{State, Update, Updates, commit, states, updates};
pub use history::{Change, History, Since};
pub use info::Info;
pub use json::Json;
pub use notes::Note;
pub use origins::remember;
pub use pacman::{Local, clean, locals};
pub use plan::{Choice, For, Gone, MANY, Offer, Package, Part, Plan};
pub use process::{Plain, Room, sweep};
pub use recipe::{File, Recipe, is_address, recipes};
pub use root::{Action, Reason, Root, Told, serve};
pub use shelf::Shelf;
pub use vaur::Verdict;
pub use versions::{compare, fits, wish};

/// How it's to be done. Each run needs new ones: once VAUR has failed, nobody with these or a copy of them asks it any more. Several that follow each other may be made from the same ones with [`Options::again`].
#[derive(Clone, Debug)]
pub struct Options {
    /** Where to work. Whatever is in there may be deleted at any time. */ pub cache: PathBuf,
    /** A file with what recipes made that wasn't what they say, see [`Note`]. It's in the cache unless that doesn't stay. */ pub notes: PathBuf,
    /** Where the AUR is: its interface, its git repositories and its pages, all below this address. It has to begin with `https://`. */ pub aur: String,
    /** Recipes come from VAUR where that has found them harmless, and what it says about the others is told. Otherwise they all come from the AUR. */ pub vaur: bool,
    /** Builds are shut in. */ pub sandbox: bool,
    /** What was asked for is installed for others, as if it were a dependency. What's there already stays what it was. */ pub asdeps: bool,
    /** Those from the AUR that are asked for are built and installed even if they're there already. */ pub rebuild: bool,
    /** What can't be installed is left out, and the rest is planned without it. */ pub partial: bool,
    /** Nothing that's installed goes because a new one can't be there together with it. That's `Removes` then, but for what's [`Gone::automatic`]. */ pub keeps: bool,
    /** Of several that provide what something else needs, these are taken, whatever pacman or the votes would say. */ pub prefer: Vec<String>,
    /** What else in the repositories provides something is looked for as well, for whoever shows [`Plan::choices`]. That takes longer. */ pub choices: bool,
    /** Recipes come with what they were before, and with all the AUR says about them, or VAUR if the AUR wasn't waited for. That's for whoever looks through them, and takes longer. */ pub history: bool,
    /** Recipes the caller has already, which somebody may have read. They're taken as they are, whatever the AUR has by now. If VAUR has found one unsafe since, it's that all the same. */ pub recipes: Vec<Arc<Recipe>>,
    /** What's fetched for a build stays in the cache for the next one of the same recipe. */ pub keep_sources: bool,
    pub(crate) theirs: String,
    pub(crate) patience: Patience,
}
impl Options {
    /// Shut in if that's possible here.
    pub fn new(cache: PathBuf) -> Self { let sandbox = jail::works(&cache); Options { notes: cache.join("made"), cache, aur: recipe::AUR.into(), vaur: true, sandbox, asdeps: false, rebuild: false, partial: false, keeps: false, prefer: vec![], choices: true, history: false, recipes: vec![], keep_sources: false, theirs: String::new(), patience: Patience::default() } }
    /// The same for one more run that follows soon. VAUR has all its time again for that, unless it has failed already.
    pub fn again(&self) -> Self { Options { patience: self.patience.again(), ..self.clone() } }
    /// Builds go by what this file says about compiling and packing, which is read as makepkg reads `makepkg.conf`: `MAKEFLAGS`, `NINJAFLAGS`, `CFLAGS`, `CXXFLAGS`, `CPPFLAGS`, `LDFLAGS`, `LTOFLAGS`, `RUSTFLAGS`, `PACKAGER` and `OPTIONS`. Not for root, as it's run by bash.
    pub fn settings(&mut self, file: &std::path::Path, stop: &AtomicBool) -> Result<(), Fail> { self.theirs = jail::theirs(file, stop)?; Ok(()) }
}

/// Why something can't be done, or wasn't.
#[derive(Clone, PartialEq, Debug)]
pub enum Fail {
    /** There are no such packages. */ Missing(Vec<String>),
    /** Nobody has what `by` needs. */ Needs { what: String, by: String },
    /** These need each other to be built. */ Cycle(Vec<String>),
    /** It isn't for this processor. */ Arch(String),
    /** These two can't be there together. */ Conflict(String, String),
    /** Installed packages that wouldn't work any more, as these that they need would have to go for a new one, or as a new one isn't what they need. */ Breaks { broken: Vec<String>, gone: Vec<String> },
    /** Installed packages that would have to go for `by`, see [`Options::keeps`]. */ Removes { by: String, gone: Vec<String> },
    /** The whole system has to be updated first. These would be updated on their own otherwise, or pacman has no lists yet or old ones. */ Outdated(Vec<String>),
    /** A recipe that can't be read. */ Recipe(String),
    /** Nobody can be reached. */ Offline,
    /** This server answers, but with nothing of use. */ Server(String),
    /** This one has been asked too much, and wants to be left alone for a while. */ Busy(String),
    /** It couldn't be built. */ Build { base: String, why: Why },
    /** What it was built from needs that sandbox, which there isn't here. */ Sandbox,
    /** VAUR has found these to be unsafe, and the caller won't have them. This never comes from here. */ Unsafe(Vec<String>),
    /** These are more recipes than one plan may have, which is [`MANY`]. */ Many,
    /** It isn't any more what it was when it was planned. */ Changed,
    /** Files that belong to something else are in the way. */ Files,
    /** The user didn't become root. */ Root,
    /** The part that runs as root has ended before its time. */ Lost,
    /** Somebody else is installing something, or was cut off while they did. */ Locked,
    Space, Stopped, Other(String),
}
impl Fail {
    /// A name for other programs, and what it's about.
    pub fn kind(&self) -> (&'static str, Vec<&str>) {
        fn all(v: &[String]) -> Vec<&str> { v.iter().map(String::as_str).collect() }
        match self {
            Fail::Missing(v) => ("missing", all(v)), Fail::Needs { what, by } => ("needs", vec![what, by]), Fail::Cycle(v) => ("cycle", all(v)), Fail::Arch(n) => ("arch", vec![n]), Fail::Conflict(a, b) => ("conflict", vec![a, b]),
            Fail::Breaks { broken, .. } => ("breaks", all(broken)), Fail::Removes { by, gone } => ("removes", std::iter::once(by.as_str()).chain(all(gone)).collect()), Fail::Outdated(v) => ("outdated", all(v)), Fail::Recipe(b) => ("recipe", vec![b]), Fail::Offline => ("offline", vec![]), Fail::Server(s) => ("server", vec![s]), Fail::Busy(s) => ("busy", vec![s]), Fail::Build { base, .. } => ("build", vec![base]),
            Fail::Sandbox => ("sandbox", vec![]), Fail::Unsafe(v) => ("unsafe", all(v)), Fail::Many => ("many", vec![]), Fail::Changed => ("changed", vec![]), Fail::Files => ("files", vec![]), Fail::Root => ("root", vec![]), Fail::Lost => ("lost", vec![]), Fail::Locked => ("locked", vec![]), Fail::Space => ("space", vec![]), Fail::Stopped => ("stopped", vec![]), Fail::Other(s) => ("other", vec![s]),
        }
    }
    pub fn json(&self) -> Json {
        let (k, mut v) = self.kind();
        let why = if let Fail::Build { why, .. } = self { let (w, n) = why.kind(); v.extend(n); Some(w) } else { None };
        let mut m = vec![("kind".to_owned(), k.into()), ("names".into(), v.into_iter().map(Json::from).collect::<Vec<_>>().into())];
        m.extend(why.map(|w| ("why".into(), w.into())));
        Json::Map(m)
    }
}
impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self { if matches!(e.raw_os_error(), Some(libc::ENOSPC | libc::EDQUOT)) { Fail::Space } else { Fail::Other(e.to_string()) } }
}

/// Works out all it takes to install these packages, from pacman's repositories or the AUR, and fetches their recipes. One that's called `aur/NAME` only counts if it's in the AUR.
pub fn plan(names: &[String], o: &Options, stop: &AtomicBool) -> Result<Plan, Fail> { plan::make(names, false, o, stop) }

/// The same with each of them, so many at once. Whoever is done takes the next one, so nobody waits for the slowest.
fn each<A: Sync, B: Send>(v: &[A], once: usize, f: &(dyn Fn(&A) -> B + Sync)) -> Vec<B> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let some = || { let mut out = vec![]; loop { let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed); let Some(a) = v.get(n) else { return out }; out.push((n, f(a))); } };
    let mut all: Vec<(usize, B)> = std::thread::scope(|s| (0..once.min(v.len())).map(|_| s.spawn(some)).collect::<Vec<_>>().into_iter().flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect());
    all.sort_by_key(|a| a.0);
    all.into_iter().map(|a| a.1).collect()
}
