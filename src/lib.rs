//! Installs packages from the AUR, step by step: [`plan`] works out all that's to be installed and fetches the recipes, [`Plan::build`] builds them, and [`Root::run`] has pacman install something. In between it's the caller's to decide.
//!
//! Nothing in here asks anybody anything or says anything to them, and nothing of a recipe runs before [`Plan::build`].

mod build;
mod check;
mod door;
mod fresh;
mod info;
mod jail;
mod json;
mod pacman;
mod plan;
mod process;
mod recipe;
mod root;
mod vaur;
mod versions;
mod web;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use vaur::Patience;

pub use build::{Built, Odd, Why};
pub use check::Item;
pub use fresh::{Update, Updates, updates};
pub use info::Info;
pub use json::Json;
pub use pacman::{Local, clean, locals};
pub use plan::{For, Gone, Package, Part, Plan};
pub use process::{Plain, Room};
pub use recipe::{File, Recipe};
pub use root::{Action, Reason, Root, Told, serve};
pub use vaur::Verdict;
pub use versions::compare;

/// How it's to be done. Each run needs new ones: once VAUR has failed, nobody with these or a copy of them asks it any more.
#[derive(Clone, Debug)]
pub struct Options {
    /** Where to work. Whatever is in there may be deleted at any time. */ pub cache: PathBuf,
    /** Recipes come from VAUR where that has found them harmless, and what it says about the others is told. Otherwise they all come from the AUR. */ pub vaur: bool,
    /** Builds are shut in. */ pub sandbox: bool,
    /** What was asked for is installed for others, as if it were a dependency. What's there already stays what it was. */ pub asdeps: bool,
    pub(crate) patience: Patience,
}
impl Options {
    /// Shut in if that's possible here.
    pub fn new(cache: PathBuf) -> Self { let sandbox = jail::works(&cache); Options { cache, vaur: true, sandbox, asdeps: false, patience: Patience::default() } }
}

/// Why something can't be done, or wasn't.
#[derive(Clone, PartialEq, Debug)]
pub enum Fail {
    /** There are no such packages. */ Missing(Vec<String>),
    /** Nobody has what `by` needs. */ Needs { what: String, by: String },
    /** These need each other to be built. */ Cycle(Vec<String>),
    /** It isn't for this processor. */ Arch(String),
    /** These two can't be there together. */ Conflict(String, String),
    /** Installed packages that wouldn't work any more. */ Breaks(Vec<String>),
    /** The whole system has to be updated first. These would be updated on their own otherwise, or pacman has no lists yet or old ones. */ Outdated(Vec<String>),
    /** A recipe that can't be read. */ Recipe(String),
    /** Nobody can be reached. */ Offline,
    /** This server answers, but with nothing of use. */ Server(String),
    /** It couldn't be built. */ Build { base: String, why: Why },
    /** What it was built from needs that sandbox, which there isn't here. */ Sandbox,
    /** It isn't any more what it was when it was planned. */ Changed,
    /** Files that belong to something else are in the way. */ Files,
    /** The user didn't become root. */ Root,
    /** The part that runs as root has ended before its time. */ Lost,
    /** Somebody else is installing something, or was cut off while they did. */ Locked,
    Space, Stopped, Other(String),
}
impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self { if matches!(e.raw_os_error(), Some(libc::ENOSPC | libc::EDQUOT)) { Fail::Space } else { Fail::Other(e.to_string()) } }
}

/// Works out all it takes to install these packages, from pacman's repositories or the AUR, and fetches their recipes.
pub fn plan(names: &[String], o: &Options, stop: &AtomicBool) -> Result<Plan, Fail> { plan::make(names, &[], o, stop) }

/// How many are asked for at once.
const ONCE: usize = 8;
fn each<A: Sync, B: Send>(v: &[A], f: &(dyn Fn(&A) -> Result<B, Fail> + Sync)) -> Result<Vec<B>, Fail> {
    let mut out = vec![];
    for c in v.chunks(ONCE) { out.extend(std::thread::scope(|s| c.iter().map(|a| s.spawn(|| f(a))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap_or(Err(Fail::Stopped))).collect::<Result<Vec<_>, _>>())?); }
    Ok(out)
}
