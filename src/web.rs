//! Asking the servers, with curl, which pacman needs too.

use std::fs;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::process::{Room, command, run};

/// What came instead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Miss { /** The server says there's no such thing. */ Gone, /** It answers, but with nothing of use. */ Server, /** Nobody answers. */ Down }

/// What an answer may have, in bytes, and how long all of them together may take, in seconds.
const MOST: usize = 4 << 20;
const LONG: u64 = 40;

/// Several small files at once, each or what came instead. Nothing about the user goes along.
pub fn get(urls: &[String], room: &Room, stop: &AtomicBool) -> Vec<Result<Vec<u8>, Miss>> {
    if urls.is_empty() { return vec![]; }
    let to = |n: usize| room.path().join(format!("answer-{n}"));
    let mut c = command("/usr/bin/curl");
    c.args(["-q", "-gsL", "--max-redirs", "8", "--connect-timeout", "10", "--max-time", &LONG.to_string(), "--max-filesize", &MOST.to_string(), "--proto", "=https", "--proto-redir", "=https", "-A", "simaur"]);
    c.args(["--parallel", "--parallel-max", "8", "-w", "%{urlnum} %{http_code} %{exitcode}\\n"]);
    for (n, u) in urls.iter().enumerate() { c.arg("-o").arg(to(n)).arg("--url").arg(u); }
    bounded(&mut c, MOST);
    let (mut said, mut out) = (String::new(), vec![Err(Miss::Down); urls.len()]);
    run(&mut c, stop, Some(Duration::from_secs(LONG * 2)), false, &mut |b| said += &String::from_utf8_lossy(b)).ok();
    for l in said.lines() {
        let [n, code, end] = l.split(' ').map(|w| w.parse::<usize>().unwrap_or(usize::MAX)).collect::<Vec<_>>()[..] else { continue };
        if let Some(o) = out.get_mut(n) { *o = answer(code, end).and_then(|()| fs::read(to(n)).map_err(|_| Miss::Server)); }
    }
    for n in 0..urls.len() { fs::remove_file(to(n)).ok(); }
    out
}
fn answer(code: usize, end: usize) -> Result<(), Miss> { match code { 200 if end == 0 => Ok(()), 404 | 410 => Err(Miss::Gone), 0 => Err(Miss::Down), 200 if end != 63 => Err(Miss::Down), _ => Err(Miss::Server) } }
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
        for (a, m) in [((200, 0), Ok(())), ((404, 0), Err(Miss::Gone)), ((502, 0), Err(Miss::Server)), ((403, 0), Err(Miss::Server)), ((0, 6), Err(Miss::Down)), ((200, 28), Err(Miss::Down)), ((200, 63), Err(Miss::Server))] { assert_eq!(answer(a.0, a.1), m, "{a:?}"); }
        assert_eq!(escape("libstdc++.so=6-64"), "libstdc%2B%2B.so%3D6-64");
    }
}
