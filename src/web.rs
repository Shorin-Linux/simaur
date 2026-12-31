//! Asking the servers, with curl, which pacman needs too.

use std::fs;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::process::{Room, command, run};

/// What came instead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Miss { /** The server says there's no such thing. */ Gone, /** It answers, but with nothing of use. */ Server, /** It has been asked too much. */ Busy, /** Nobody answers. */ Down }

/// What an answer may have, in bytes, and how long one may take, in seconds.
const MOST: usize = 4 << 20;
const LONG: u64 = 40;
/// Where there's an end to it, one that says nothing for so long isn't waited for any more, in seconds.
const STILL: &str = "10";
/// As many are asked for at once, but more if there are very many.
const ONCE: std::ops::RangeInclusive<usize> = 8..=32;

/// Several small files at once, each or what came instead. `end` is when it's over for all of them. Nothing about the user goes along.
pub fn get(urls: &[String], room: &Room, stop: &AtomicBool, end: Option<Instant>) -> Vec<Result<Vec<u8>, Miss>> {
    if urls.is_empty() { return vec![]; }
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let own = NEXT.fetch_add(1, Relaxed);
    let (to, list) = (|n: usize| room.path().join(format!("answer-{own}-{n}")), format!("answers-{own}"));
    let mut c = command("/usr/bin/curl");
    c.args(["-q", "-gsL", "--max-redirs", "8", "--connect-timeout", "10", "--max-time", &LONG.to_string(), "--max-filesize", &MOST.to_string(), "--proto", "=https", "--proto-redir", "=https", "-A", "simaur"]);
    if end.is_some() { c.args(["--speed-limit", "1", "--speed-time", STILL]); }
    c.args(["--parallel", "--parallel-max", &(urls.len() / 16).clamp(*ONCE.start(), *ONCE.end()).to_string()]);
    // Each is noted as soon as it's there, so that those count if it's to end before the last one is.
    c.current_dir(room.path()).args(["-w", &format!("%output{{>>{list}}}%{{urlnum}} %{{http_code}} %{{exitcode}}\\n")]);
    for (n, u) in urls.iter().enumerate() { c.arg("-o").arg(to(n)).arg("--url").arg(u); }
    bounded(&mut c, MOST);
    let mut out = vec![Err(Miss::Down); urls.len()];
    run(&mut c, stop, Some(within(Duration::from_secs(LONG * 2), end)), false, &mut |_| {}).ok();
    for l in fs::read_to_string(room.path().join(&list)).unwrap_or_default().lines() {
        let [n, code, end] = l.split(' ').map(|w| w.parse::<usize>().unwrap_or(usize::MAX)).collect::<Vec<_>>()[..] else { continue };
        if let Some(o) = out.get_mut(n) { *o = answer(code, end).and_then(|()| fs::read(to(n)).map_err(|_| Miss::Server)); }
    }
    for f in (0..urls.len()).map(to).chain([room.path().join(&list)]) { fs::remove_file(f).ok(); }
    out
}
/// So long, or as long as there is.
pub fn within(long: Duration, end: Option<Instant>) -> Duration { end.map_or(long, |e| e.saturating_duration_since(Instant::now()).min(long)) }
fn answer(code: usize, end: usize) -> Result<(), Miss> { match code { 200 if end == 0 => Ok(()), 404 | 410 => Err(Miss::Gone), 429 => Err(Miss::Busy), 0 => Err(Miss::Down), 200 if end != 63 => Err(Miss::Down), _ => Err(Miss::Server) } }
/// Whatever comes out of it, no file gets larger than `most`.
fn bounded(c: &mut Command, most: usize) {
    let most = libc::rlimit { rlim_cur: most as u64, rlim_max: most as u64 };
    // SAFETY: only system calls. It's told that it can't write any more, and isn't killed for trying.
    unsafe { c.pre_exec(move || { libc::signal(libc::SIGXFSZ, libc::SIG_IGN); if libc::setrlimit(libc::RLIMIT_FSIZE, &most) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) } }); }
}
/// As a part of an address.
pub fn escape(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_file_gets_larger() {
        let d = tempfile::tempdir().unwrap();
        let of = |n: u32| { let f = d.path().join("f"); let mut c = Command::new("sh"); c.args(["-c", &format!("head -c {n} /dev/zero > \"$0\"")]).arg(&f).stderr(std::process::Stdio::null()); bounded(&mut c, 4096); (c.status().unwrap().success(), f.metadata().unwrap().len()) };
        assert_eq!((of(4096), of(100_000)), ((true, 4096), (false, 4096)));
    }
    #[test]
    fn why_nothing_came() {
        for (a, m) in [((200, 0), Ok(())), ((404, 0), Err(Miss::Gone)), ((502, 0), Err(Miss::Server)), ((403, 0), Err(Miss::Server)), ((429, 0), Err(Miss::Busy)), ((0, 6), Err(Miss::Down)), ((200, 28), Err(Miss::Down)), ((200, 63), Err(Miss::Server))] { assert_eq!(answer(a.0, a.1), m, "{a:?}"); }
        assert_eq!(escape("libstdc++.so=6-64"), "libstdc%2B%2B.so%3D6-64");
    }
}
