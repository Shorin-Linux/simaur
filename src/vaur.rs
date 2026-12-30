//! VAUR, which has looked through many recipes. It's only an addition: whatever is wrong with it, all goes on without it, and what that takes is a few seconds, once.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{ScopedJoinHandle, sleep};
use std::time::{Duration, Instant};

use crate::json::Json;
use crate::pacman::clean;
use crate::recipe::is_commit;
use crate::web::Miss;
use crate::Fail;

pub const VAUR: &str = "https://vaur.butterfly.so";
/// As long may others wait for nothing but VAUR, in all.
const LEFT: Duration = Duration::from_secs(5);
/// If it takes longer than that to hand out a recipe, the AUR's asked for it as well.
const EARLY: Duration = Duration::from_secs(1);
/// How often it's looked whether it's there.
pub const SOON: Duration = Duration::from_millis(10);

/// What it says about a recipe.
#[derive(Clone, PartialEq, Debug)]
pub enum Verdict {
    /** It was looked through in just this state, and is harmless: how much of a danger it still is, from 1 to 10, if VAUR says that. */ Safe { danger: Option<u8> },
    /** It was looked through and isn't: how much of a danger it is, and why. */ Unsafe { danger: u8, why: String },
    /** Nobody has looked through it, or only through an older state that won't do. */ New,
    /** VAUR couldn't be asked, didn't answer as it should, or wasn't to be asked. */ Unknown,
}
impl Verdict {
    /// For other programs.
    pub fn name(&self) -> &'static str { match self { Verdict::Safe { .. } => "safe", Verdict::Unsafe { .. } => "unsafe", Verdict::New => "new", Verdict::Unknown => "unknown" } }
    pub(crate) fn danger(&self) -> (u8, &str) { match self { Verdict::Unsafe { danger, why } => (*danger, why), Verdict::Safe { danger } => (danger.unwrap_or(0), ""), _ => (0, "") } }
}
/// Its answer about one package, if it's one: none without a word about how that was judged. What's safe comes with the state that is, or else it isn't known to be.
pub fn judged(j: &Json) -> Result<(Verdict, Option<String>), Miss> {
    // Rather more than less if it's something in between.
    let danger = j.number("Score").map(|n| n.ceil().clamp(1.0, 10.0) as u8);
    Ok(match (j.get("Status").ok_or(Miss::Server)?, j.text("Commit").filter(|c| is_commit(c))) {
        (Json::Text(s), Some(c)) if s == "safe" => (Verdict::Safe { danger }, Some(c.to_owned())),
        (Json::Text(s), None) if s == "safe" => (Verdict::Unknown, None),
        (Json::Text(s), _) if s == "unsafe" => {
            let why: Vec<String> = j.list("Findings").iter().filter_map(|f| if let Json::Text(t) = f { Some(clean(t)) } else { None }).collect();
            (Verdict::Unsafe { danger: danger.unwrap_or(10), why: why.join(" ").chars().take(2000).collect() }, None)
        }
        _ => (Verdict::New, None),
    })
}

/// What's left of the patience with it, for all that's done with the same `Options`.
#[derive(Clone, Debug, Default)]
pub struct Patience(Arc<Mutex<State>>, Arc<Failed>);
#[derive(Debug)]
struct State { left: Duration, /** How many wait just now, and since when somebody does. */ waits: u32, since: Instant }
impl Default for State { fn default() -> Self { State { left: LEFT, waits: 0, since: Instant::now() } } }
/// It didn't answer, or didn't hand out a recipe.
#[derive(Debug, Default)]
struct Failed { mute: AtomicBool, shut: AtomicBool }
impl Patience {
    fn state(&self) -> MutexGuard<'_, State> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
    /// Whether it's to be asked, and whether a recipe is to be fetched from there.
    pub fn asks(&self) -> bool { !self.1.mute.load(Relaxed) && !self.state().left.is_zero() }
    pub fn takes(&self) -> bool { !self.1.shut.load(Relaxed) && !self.state().left.is_zero() }
    /// From now on not.
    pub fn no_answer(&self) { self.1.mute.store(true, Relaxed); }
    pub fn no_recipe(&self) { self.1.shut.store(true, Relaxed); }
    /// All of it again for something else, unless it has failed.
    pub fn again(&self) -> Patience { Patience(Arc::default(), self.1.clone()) }
    /// From now on there's nothing else to wait for, until this goes. Those who wait at once don't count twice.
    fn wait(&self) -> Wait<'_> { let mut s = self.state(); if s.waits == 0 { s.since = Instant::now(); } s.waits += 1; Wait(self) }
    /// Waits for this to end by itself, or has it end with `off`.
    pub fn until<T>(&self, t: ScopedJoinHandle<T>, off: &AtomicBool, stop: &dyn Fn() -> bool) -> Option<T> {
        let w = self.wait();
        while !t.is_finished() { if w.is_over() || stop() { off.store(true, Relaxed); } sleep(SOON); }
        t.join().ok()
    }
    /// What it hands out, or what others do: once it can't, or if that has been there for too long. Each is told when nobody wants it any more.
    pub fn or_else<T: Send>(&self, stop: &AtomicBool, theirs: &Get<T>, others: &Get<T>) -> Result<T, Fail> {
        if !self.takes() { return others(stop); }
        let (no, nor) = (AtomicBool::new(false), AtomicBool::new(false));
        std::thread::scope(|s| {
            let theirs = s.spawn(|| theirs(&no));
            let (begun, mut other, mut waits) = (Instant::now(), None, None);
            while !theirs.is_finished() {
                if stop.load(Relaxed) { no.store(true, Relaxed); nor.store(true, Relaxed); }
                if other.is_none() && begun.elapsed() > EARLY { other = Some(s.spawn(|| others(&nor))); }
                if waits.is_none() && other.as_ref().is_some_and(ScopedJoinHandle::is_finished) { waits = Some(self.wait()); }
                if waits.as_ref().is_some_and(Wait::is_over) { no.store(true, Relaxed); }
                sleep(SOON);
            }
            drop(waits);
            match theirs.join().unwrap_or(Err(Fail::Stopped)) {
                // Nor would it help to ask others.
                r @ (Ok(_) | Err(Fail::Space | Fail::Other(_))) => { nor.store(true, Relaxed); return r; }
                // This one isn't as it should be, which says nothing about the rest.
                Err(Fail::Recipe(_) | Fail::Missing(_)) => {}
                // It was cut off, and may well have had it.
                Err(_) if stop.load(Relaxed) => { nor.store(true, Relaxed); return Err(Fail::Stopped); }
                Err(_) => self.no_recipe(),
            }
            let Some(other) = other else { return others(stop) };
            while !other.is_finished() { if stop.load(Relaxed) { nor.store(true, Relaxed); } sleep(SOON); }
            other.join().unwrap_or(Err(Fail::Stopped))
        })
    }
}
type Get<'a, T> = dyn Fn(&AtomicBool) -> Result<T, Fail> + Sync + 'a;
struct Wait<'a>(&'a Patience);
impl Wait<'_> { fn is_over(&self) -> bool { let s = self.0.state(); s.since.elapsed() >= s.left } }
impl Drop for Wait<'_> { fn drop(&mut self) { let mut s = self.0.state(); s.waits -= 1; if s.waits == 0 { s.left = s.left.saturating_sub(s.since.elapsed()); } } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_it_says() {
        let of = |s: &str| judged(&Json::read(s).unwrap());
        let c = "a1".repeat(20);
        assert_eq!(of(&format!(r#"{{"Status":"safe","Commit":"{c}"}}"#)), Ok((Verdict::Safe { danger: None }, Some(c.clone()))));
        for (n, d) in [("3", 3), ("7", 7), ("5.5", 6), ("0", 1), ("80", 10)] { assert_eq!(of(&format!(r#"{{"Status":"safe","Commit":"{c}","Score":{n}}}"#)), Ok((Verdict::Safe { danger: Some(d) }, Some(c.clone())))); }
        // Which state that would be isn't known.
        for no in [r#"{"Status":"safe"}"#, r#"{"Status":"safe","Commit":null}"#, r#"{"Status":"safe","Commit":"HEAD"}"#] { assert_eq!(of(no), Ok((Verdict::Unknown, None)), "{no}"); }
        assert_eq!(of(&format!(r#"{{"Status":"unsafe","Commit":"{c}","Score":80,"Findings":["a\u001b[2J","b"]}}"#)), Ok((Verdict::Unsafe { danger: 10, why: "a[2J b".into() }, None)));
        assert_eq!((of(r#"{"Status":"unsafe"}"#), of(r#"{"Status":null}"#), of(r#"{"Status":"waiting"}"#)), (Ok((Verdict::Unsafe { danger: 10, why: String::new() }, None)), Ok((Verdict::New, None)), Ok((Verdict::New, None))));
        assert_eq!((of("{}"), of("[]"), of(r#"{"error":"down"}"#)), (Err(Miss::Server), Err(Miss::Server), Err(Miss::Server)));
    }
    #[test]
    fn waits_only_so_long() {
        let p = Patience::default();
        p.state().left = Duration::from_millis(300);
        // Two who wait at once.
        { let (a, b) = (p.wait(), p.wait()); sleep(Duration::from_millis(100)); assert!(!a.is_over() && !b.is_over()); }
        let left = p.state().left;
        assert!(left > Duration::from_millis(80) && left <= Duration::from_millis(200), "{left:?}");
        assert!(p.asks() && p.takes());
        let (off, begun) = (AtomicBool::new(false), Instant::now());
        let r = std::thread::scope(|s| p.until(s.spawn(|| { while !off.load(Relaxed) { sleep(SOON); } 7 }), &off, &|| false));
        assert!(r == Some(7) && begun.elapsed() < Duration::from_secs(2) && !p.asks() && !p.takes());
        let p = Patience::default();
        // Others that know of it as well.
        p.clone().no_answer();
        assert!(!p.asks() && p.takes());
        p.no_recipe();
        assert!(!p.takes());
        // Being stopped is no failure of theirs.
        let (p, stop) = (Patience::default(), AtomicBool::new(false));
        let r: Result<(), Fail> = p.or_else(&stop, &|no| { stop.store(true, Relaxed); while !no.load(Relaxed) { sleep(SOON); } Err(Fail::Offline) }, &|_| panic!("nobody else is to be asked"));
        assert!(r == Err(Fail::Stopped) && p.again().takes());
        let r = p.or_else(&AtomicBool::new(false), &|_| Err(Fail::Offline), &|_| Ok(1));
        assert!(r == Ok(1) && !p.again().takes());
        // One more run gets all the time again, but not from somebody who doesn't answer.
        let p = Patience::default();
        p.state().left = Duration::ZERO;
        assert!(!p.asks() && p.again().asks() && p.again().takes());
        p.again().no_answer();
        assert!(!p.again().asks() && p.again().takes());
    }
    #[test]
    fn others_step_in() {
        let (stop, hangs) = (AtomicBool::new(false), |off: &AtomicBool| { while !off.load(Relaxed) { sleep(SOON); } Err(Fail::Offline) });
        let of = |p: &Patience, theirs: &Get<&'static str>| { let begun = Instant::now(); (p.or_else(&stop, theirs, &|_| Ok("other")), begun.elapsed() < EARLY, p.takes()) };
        let p = Patience::default();
        assert_eq!(of(&p, &|_| Ok("theirs")), (Ok("theirs"), true, true));
        // One that isn't as it should be, and a server that fails.
        assert_eq!((of(&p, &|_| Err(Fail::Recipe("a".into()))), of(&p, &|_| Err(Fail::Space))), ((Ok("other"), true, true), (Err(Fail::Space), true, true)));
        assert_eq!((of(&p, &|_| Err(Fail::Server("x".into()))), of(&p, &|_| Ok("theirs"))), ((Ok("other"), true, false), (Ok("other"), true, false)));
        let p = Patience::default();
        // A bit late, but it's still the one.
        assert_eq!(of(&p, &|_| { sleep(EARLY * 2); Ok("theirs") }).0, Ok("theirs"));
        p.state().left = Duration::from_millis(200);
        assert_eq!(of(&p, &hangs), (Ok("other"), false, false));
        // The user wants neither.
        let p = Patience::default();
        let r = std::thread::scope(|s| { s.spawn(|| { sleep(EARLY / 5); stop.store(true, Relaxed); }); p.or_else(&stop, &hangs, &hangs) });
        assert_eq!((r, p.takes()), (Err(Fail::Stopped), true));
    }
}
