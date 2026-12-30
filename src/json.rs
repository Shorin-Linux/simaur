//! Just as much of JSON as the servers' answers and ours need.

#[derive(Clone, Debug, PartialEq)]
pub enum Json { Null, Bool(bool), Number(f64), Text(String), List(Vec<Json>), Map(Vec<(String, Json)>) }
impl Json {
    pub fn read(s: &str) -> Option<Json> {
        let mut at = s.trim_start();
        let v = value(&mut at, 0)?;
        at.trim_start().is_empty().then_some(v)
    }
    pub fn get(&self, k: &str) -> Option<&Json> { if let Json::Map(m) = self { m.iter().find(|e| e.0 == k).map(|e| &e.1) } else { None } }
    pub fn text(&self, k: &str) -> Option<&str> { if let Some(Json::Text(t)) = self.get(k) { Some(t) } else { None } }
    pub fn number(&self, k: &str) -> Option<f64> { if let Some(Json::Number(t)) = self.get(k) { Some(*t) } else { None } }
    pub fn is(&self, k: &str) -> bool { self.get(k) == Some(&Json::Bool(true)) }
    pub fn list(&self, k: &str) -> &[Json] { if let Some(Json::List(l)) = self.get(k) { l } else { &[] } }
}
impl From<&str> for Json { fn from(s: &str) -> Self { Json::Text(s.into()) } }
impl From<&String> for Json { fn from(s: &String) -> Self { Json::Text(s.clone()) } }
impl From<bool> for Json { fn from(b: bool) -> Self { Json::Bool(b) } }
impl From<u64> for Json { fn from(n: u64) -> Self { Json::Number(n as f64) } }
impl From<Vec<Json>> for Json { fn from(v: Vec<Json>) -> Self { Json::List(v) } }
impl<const N: usize> From<[(&str, Json); N]> for Json { fn from(v: [(&str, Json); N]) -> Self { Json::Map(v.into_iter().map(|(k, v)| (k.into(), v)).collect()) } }
impl Json {
    /// As text again.
    pub fn write(&self) -> String {
        let list = |v: Vec<String>| v.join(",");
        match self {
            Json::Null => "null".into(), Json::Bool(b) => b.to_string(), Json::Number(n) => n.to_string(), Json::Text(t) => quoted(t),
            Json::List(v) => format!("[{}]", list(v.iter().map(Json::write).collect())), Json::Map(v) => format!("{{{}}}", list(v.iter().map(|(k, v)| format!("{}:{}", quoted(k), v.write())).collect())),
        }
    }
}
fn quoted(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() { match c { '"' => o += "\\\"", '\\' => o += "\\\\", '\n' => o += "\\n", c if c.is_control() => o += &format!("\\u{:04x}", c as u32), c => o.push(c) } }
    o.push('"');
    o
}
fn value(s: &mut &str, deep: u8) -> Option<Json> {
    fn eat(s: &mut &str, c: char) -> bool { *s = s.trim_start(); s.strip_prefix(c).map(|r| *s = r).is_some() }
    if deep > 32 { return None; }
    *s = s.trim_start();
    for (w, v) in [("null", Json::Null), ("true", Json::Bool(true)), ("false", Json::Bool(false))] { if let Some(r) = s.strip_prefix(w) { *s = r; return Some(v); } }
    if s.starts_with('"') { return word(s).map(Json::Text); }
    if eat(s, '[') {
        let mut v = vec![];
        if eat(s, ']') { return Some(Json::List(v)); }
        loop { v.push(value(s, deep + 1)?); if eat(s, ',') { continue; } return eat(s, ']').then_some(Json::List(v)); }
    }
    if eat(s, '{') {
        let mut v = vec![];
        if eat(s, '}') { return Some(Json::Map(v)); }
        loop {
            *s = s.trim_start();
            let k = word(s)?;
            if !eat(s, ':') { return None; }
            v.push((k, value(s, deep + 1)?));
            if eat(s, ',') { continue; }
            return eat(s, '}').then_some(Json::Map(v));
        }
    }
    let n = s.find(|c: char| !matches!(c, '0'..='9' | '-' | '+' | '.' | 'e' | 'E')).unwrap_or(s.len());
    let v = s[..n].parse().ok()?;
    *s = &s[n..];
    Some(Json::Number(v))
}
fn word(s: &mut &str) -> Option<String> {
    let r = s.strip_prefix('"')?;
    // Nearly all of them are as they are.
    let end = r.bytes().position(|b| matches!(b, b'"' | b'\\'))?;
    if r.as_bytes()[end] == b'"' { *s = &r[end + 1..]; return Some(r[..end].into()); }
    let (mut out, mut i) = (String::new(), r.char_indices());
    while let Some((at, c)) = i.next() {
        match c {
            '"' => { *s = &r[at + 1..]; return Some(out); }
            '\\' => match i.next()?.1 {
                'n' => out.push('\n'), 't' => out.push('\t'), 'r' => out.push('\r'), 'b' | 'f' => {},
                'u' => {
                    let mut hex = || (0..4).try_fold(0u32, |a, _| Some(a * 16 + i.next()?.1.to_digit(16)?));
                    let a = hex()?;
                    let c = if (0xd800..0xdc00).contains(&a) { i.next().filter(|c| c.1 == '\\')?; i.next().filter(|c| c.1 == 'u')?; let b = (0..4).try_fold(0u32, |a, _| Some(a * 16 + i.next()?.1.to_digit(16)?))?; 0x10000 + ((a - 0xd800) << 10) + b.checked_sub(0xdc00)? } else { a };
                    out.push(char::from_u32(c).unwrap_or('\u{fffd}'));
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_json() {
        let j = Json::read(r#" {"a":[1,-2.5e1,null,true],"b":"x\"\u4e2d\ud83d\ude00\/","c":{},"d":[]} "#).unwrap();
        assert_eq!(Json::read(&j.write()), Some(j.clone()));
        assert_eq!(Json::from("a\u{1b}[2J\u{9b}\n").write(), r#""a\u001b[2J\u009b\n""#);
        assert_eq!((j.text("b"), j.list("a").len(), j.list("a")[1].clone(), j.get("c")), (Some("x\"中😀/"), 4, Json::Number(-25.0), Some(&Json::Map(vec![]))));
        for bad in ["", "{", "[1,", "\"", "{\"a\"}", "[1]x", "\"\\ud83d\"", "\"\\u12\"", "nul", &"[".repeat(9999)] { assert_eq!(Json::read(bad), None, "{bad:.20}"); }
    }
}
