//! "Check for updates": one HTTPS request to the GitHub releases API, made
//! only when the user clicks the button. Hush never checks on its own.

use std::{cmp::Ordering, sync::mpsc};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    },
};

const TIMEOUT_MS: i32 = 10_000;
const MAX_BODY: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    UpToDate,
    Available { version: String, url: String },
}

/// `(owner, repo)` from a github.com repository URL, or `None`.
pub fn parse_repository(url: &str) -> Option<(String, String)> {
    let rest = url
        .trim()
        .strip_prefix("https://github.com/")
        .or_else(|| url.trim().strip_prefix("http://github.com/"))?;
    let mut parts = rest.trim_end_matches('/').split('/');
    let owner = parts.next().filter(|s| !s.is_empty())?;
    let repo = parts.next().filter(|s| !s.is_empty())?;
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let valid = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (valid(owner) && valid(repo)).then(|| (owner.to_string(), repo.to_string()))
}

/// The value of a top-level `"key": "value"` string in JSON text, or
/// None if the key is absent or the document is malformed.
///
/// The body is scanned as one JSON document: every string is consumed
/// whole, so a key inside a nested object — or inside another string's
/// value — cannot match. The returned value is fully decoded: `\"`,
/// `\\`, `\/`, the short escapes, `\uXXXX` and surrogate pairs
/// included. Anything malformed (invalid escapes, lone surrogates,
/// unescaped control characters, unterminated strings) is rejected
/// with None rather than silently guessed at. Only the top level of
/// the object is considered; that is where the fields Hush reads
/// (`tag_name`, `html_url`) live.
fn json_string(body: &str, key: &str) -> Option<String> {
    let bytes = body.as_bytes();
    let mut pos = skip_whitespace(bytes, 0);
    if bytes.get(pos) != Some(&b'{') {
        return None;
    }
    pos += 1;
    loop {
        pos = skip_whitespace(bytes, pos);
        match bytes.get(pos) {
            Some(&b'"') => {}
            Some(&b'}') => return None, // the key is not present
            _ => return None,           // malformed document
        }
        let (key_end, key_text) = read_string(bytes, pos)?;
        pos = skip_whitespace(bytes, key_end);
        if bytes.get(pos) != Some(&b':') {
            return None;
        }
        pos = skip_whitespace(bytes, pos + 1);
        if bytes.get(pos) == Some(&b'"') {
            let (value_end, value_text) = read_string(bytes, pos)?;
            if key_text == key {
                return Some(value_text);
            }
            pos = value_end;
        } else {
            // Any other value type (object, array, number, literal):
            // skip it whole and keep looking for the key.
            pos = skip_other_value(bytes, pos)?;
        }
        pos = skip_whitespace(bytes, pos);
        match bytes.get(pos) {
            Some(&b',') => pos += 1,
            Some(&b'}') => return None, // the key is not present
            _ => return None,           // malformed document
        }
    }
}

fn skip_whitespace(bytes: &[u8], mut pos: usize) -> usize {
    while matches!(
        bytes.get(pos),
        Some(&b' ') | Some(&b'\t') | Some(&b'\n') | Some(&b'\r')
    ) {
        pos += 1;
    }
    pos
}

/// Reads the JSON string starting at `start` (which must be a `"`).
/// Returns the position just past the closing quote and the decoded
/// value. Malformed strings — unterminated, invalid escapes, lone
/// surrogates, unescaped control characters, invalid UTF-8 — yield
/// None.
fn read_string(bytes: &[u8], start: usize) -> Option<(usize, String)> {
    debug_assert_eq!(bytes.get(start), Some(&b'"'));
    let mut out = String::new();
    let mut pos = start + 1;
    loop {
        let byte = *bytes.get(pos)?; // running off the end: unterminated
        match byte {
            b'"' => return Some((pos + 1, out)),
            b'\\' => {
                let escape = *bytes.get(pos + 1)?;
                match escape {
                    b'"' => {
                        out.push('"');
                        pos += 2;
                    }
                    b'\\' => {
                        out.push('\\');
                        pos += 2;
                    }
                    b'/' => {
                        out.push('/');
                        pos += 2;
                    }
                    b'b' => {
                        out.push('\u{8}');
                        pos += 2;
                    }
                    b'f' => {
                        out.push('\u{c}');
                        pos += 2;
                    }
                    b'n' => {
                        out.push('\n');
                        pos += 2;
                    }
                    b'r' => {
                        out.push('\r');
                        pos += 2;
                    }
                    b't' => {
                        out.push('\t');
                        pos += 2;
                    }
                    b'u' => {
                        let first = read_hex4(bytes, pos + 2)?;
                        let (decoded, next) = match first {
                            0xD800..=0xDBFF => {
                                // High surrogate: a low surrogate must
                                // follow, forming one character.
                                if bytes.get(pos + 6) != Some(&b'\\')
                                    || bytes.get(pos + 7) != Some(&b'u')
                                {
                                    return None;
                                }
                                let second = read_hex4(bytes, pos + 8)?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return None;
                                }
                                let combined =
                                    0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00);
                                (char::from_u32(combined)?, pos + 12)
                            }
                            0xDC00..=0xDFFF => return None, // lone low surrogate
                            other => (char::from_u32(other)?, pos + 6),
                        };
                        out.push(decoded);
                        pos = next;
                    }
                    _ => return None, // invalid escape
                }
            }
            0x00..=0x1F => return None, // unescaped control character
            _ => {
                // A plain character: copy one UTF-8 sequence. Invalid
                // sequences cannot occur in well-formed JSON text;
                // rejecting them keeps a damaged body from being
                // half-decoded.
                let end = pos + utf8_sequence_len(byte);
                if end > bytes.len() {
                    return None;
                }
                match std::str::from_utf8(&bytes[pos..end]) {
                    Ok(chunk) => out.push_str(chunk),
                    Err(_) => return None,
                }
                pos = end;
            }
        }
    }
}

/// Reads the four hex digits of a `\uXXXX` escape starting at `start`.
fn read_hex4(bytes: &[u8], start: usize) -> Option<u32> {
    let mut value = 0u32;
    for i in 0..4 {
        let digit = match bytes.get(start + i)? {
            b'0'..=b'9' => (bytes[start + i] - b'0') as u32,
            b'a'..=b'f' => (bytes[start + i] - b'a' + 10) as u32,
            b'A'..=b'F' => (bytes[start + i] - b'A' + 10) as u32,
            _ => return None,
        };
        value = value * 16 + digit;
    }
    Some(value)
}

/// Length in bytes of the UTF-8 sequence starting with `lead`.
fn utf8_sequence_len(lead: u8) -> usize {
    match lead {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1, // continuation or invalid lead; from_utf8 rejects it
    }
}

/// Skips any JSON value starting at `start` and returns the position
/// just past it. Used to move over values that are not strings while
/// looking for a top-level key.
fn skip_other_value(bytes: &[u8], start: usize) -> Option<usize> {
    let mut pos = skip_whitespace(bytes, start);
    match bytes.get(pos)? {
        b'"' => {
            let (end, _) = read_string(bytes, pos)?;
            Some(end)
        }
        b'{' | b'[' => {
            let mut depth = 0usize;
            loop {
                match bytes.get(pos)? {
                    b'"' => {
                        let (end, _) = read_string(bytes, pos)?;
                        pos = end;
                    }
                    b'{' | b'[' => {
                        depth += 1;
                        pos += 1;
                    }
                    b'}' | b']' => {
                        if depth == 0 {
                            return None; // mismatched closer
                        }
                        depth -= 1;
                        pos += 1;
                        if depth == 0 {
                            return Some(pos);
                        }
                    }
                    _ => pos += 1,
                }
            }
        }
        // Number or literal (true/false/null): run to the next
        // structural character.
        _ => {
            while !matches!(
                bytes.get(pos),
                None | Some(&b',')
                    | Some(&b'}')
                    | Some(&b']')
                    | Some(&b':')
                    | Some(&b' ')
                    | Some(&b'\t')
                    | Some(&b'\n')
                    | Some(&b'\r')
            ) {
                pos += 1;
            }
            Some(pos)
        }
    }
}

/// Splits "v0.4.10-beta.2" into numeric parts and an optional pre-release.
fn split_version(text: &str) -> (Vec<u64>, Option<String>) {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let text = text.split('+').next().unwrap_or("");
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_string())),
        None => (text, None),
    };
    let numbers = core
        .split('.')
        .map(|part| part.trim().parse::<u64>().unwrap_or(0))
        .collect();
    (numbers, pre)
}

/// Compares two pre-release strings segment by segment, numbers as numbers.
fn compare_pre(a: &str, b: &str) -> Ordering {
    let mut left = a.split(['.', '-']);
    let mut right = b.split(['.', '-']);
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

/// True when `latest` is a newer version than `current`. A pre-release
/// ("-beta") is older than the release with the same numbers.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let (mut a, pre_a) = split_version(latest);
    let (mut b, pre_b) = split_version(current);
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    match a.cmp(&b) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => match (pre_a, pre_b) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => compare_pre(&a, &b) == Ordering::Greater,
            _ => false,
        },
    }
}

fn interpret(body: &str, current: &str) -> Result<Outcome, String> {
    let tag = json_string(body, "tag_name").ok_or("Unexpected answer from GitHub.")?;
    if !is_newer(&tag, current) {
        return Ok(Outcome::UpToDate);
    }
    let url = json_string(body, "html_url")
        .filter(|url| url.starts_with("https://github.com/"))
        .ok_or("Unexpected answer from GitHub.")?;
    Ok(Outcome::Available {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        url,
    })
}

/// Starts the check on a background thread. Returns `None` when the build
/// has no GitHub repository to ask. The result arrives on the channel.
pub fn check(repository: &str) -> Option<mpsc::Receiver<Result<Outcome, String>>> {
    let (owner, repo) = parse_repository(repository)?;
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("hush-update-check".into())
        .spawn(move || {
            let path = format!("/repos/{owner}/{repo}/releases/latest");
            let result = fetch("api.github.com", &path)
                .and_then(|body| interpret(&body, env!("CARGO_PKG_VERSION")));
            let _ = sender.send(result);
        })
        .ok()?;
    Some(receiver)
}

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

const NETWORK_ERROR: &str = "Could not reach GitHub. Check your connection and try again.";

fn fetch(host: &str, path: &str) -> Result<String, String> {
    unsafe {
        let session = Handle(WinHttpOpen(
            w!("Hush"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(NETWORK_ERROR.into());
        }
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)
            .map_err(|_| NETWORK_ERROR)?;
        let connection = Handle(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0));
        if connection.0.is_null() {
            return Err(NETWORK_ERROR.into());
        }
        let request = Handle(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err(NETWORK_ERROR.into());
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|_| NETWORK_ERROR)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| NETWORK_ERROR)?;

        let mut status = 0_u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut _),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(|_| NETWORK_ERROR)?;
        if status == 404 {
            return Err("No release has been published yet.".into());
        }
        if status != 200 {
            return Err(format!("GitHub answered with status {status}."));
        }

        let mut body = Vec::new();
        loop {
            let mut available = 0_u32;
            WinHttpQueryDataAvailable(request.0, &mut available).map_err(|_| NETWORK_ERROR)?;
            if available == 0 {
                break;
            }
            let mut chunk = vec![0_u8; available as usize];
            let mut read = 0_u32;
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr() as *mut _,
                available,
                &mut read,
            )
            .map_err(|_| NETWORK_ERROR)?;
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_BODY {
                return Err("Unexpected answer from GitHub.".into());
            }
        }
        Ok(String::from_utf8_lossy(&body).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_versions_are_detected() {
        assert!(is_newer("v0.4.11", "0.4.10"));
        assert!(is_newer("0.5.0", "0.4.10"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("v0.4.10", "0.4.10"));
        assert!(!is_newer("0.4.9", "0.4.10"));
        // 0.4.10 is newer than 0.4.9 (numeric, not text, comparison).
        assert!(is_newer("0.4.10", "0.4.9"));
    }

    #[test]
    fn prereleases_sort_before_the_release() {
        assert!(is_newer("0.5.0", "0.5.0-beta"));
        assert!(!is_newer("0.5.0-beta", "0.5.0"));
        assert!(is_newer("0.5.0-beta.2", "0.5.0-beta.1"));
        assert!(is_newer("0.5.0-beta.10", "0.5.0-beta.9"));
        assert!(!is_newer("0.5.0-beta", "0.5.0-beta"));
        assert!(is_newer("0.5.0-beta", "0.4.10"));
    }

    #[test]
    fn repository_url_is_parsed() {
        assert_eq!(
            parse_repository("https://github.com/acme/hush"),
            Some(("acme".into(), "hush".into()))
        );
        assert_eq!(
            parse_repository("https://github.com/acme/hush.git/"),
            Some(("acme".into(), "hush".into()))
        );
        assert_eq!(parse_repository(""), None);
        assert_eq!(parse_repository("https://example.com/acme/hush"), None);
        assert_eq!(parse_repository("https://github.com/acme"), None);
    }

    #[test]
    fn release_json_is_interpreted() {
        let body = r#"{"url":"x","html_url": "https://github.com/acme/hush/releases/tag/v0.5.0",
            "tag_name": "v0.5.0", "name": "Hush \"0.5\""}"#;
        assert_eq!(
            interpret(body, "0.4.10"),
            Ok(Outcome::Available {
                version: "0.5.0".into(),
                url: "https://github.com/acme/hush/releases/tag/v0.5.0".into()
            })
        );
        assert_eq!(interpret(body, "0.5.0"), Ok(Outcome::UpToDate));
        assert!(interpret("{}", "0.5.0").is_err());
    }

    #[test]
    fn json_string_decodes_escapes() {
        let body = r#"{"name":"quote:\" back\\ slash\/ nl:\n tab:\t cr:\r bs:\u0008 ff:\u000C"}"#;
        assert_eq!(
            json_string(body, "name"),
            Some("quote:\" back\\ slash/ nl:\n tab:\t cr:\r bs:\u{8} ff:\u{c}".into())
        );
    }

    #[test]
    fn json_string_decodes_unicode_escapes() {
        let body = r#"{"tag_name":"v\u0030\u002E5\u002E0"}"#;
        assert_eq!(json_string(body, "tag_name"), Some("v0.5.0".into()));
    }

    #[test]
    fn json_string_decodes_surrogate_pairs() {
        let body = r#"{"name":"emoji \uD83D\uDE00 done"}"#;
        assert_eq!(
            json_string(body, "name"),
            Some("emoji \u{1F600} done".into())
        );
    }

    #[test]
    fn json_string_only_matches_top_level_keys() {
        // A key inside a nested object must not match.
        let body = r#"{"release":{"tag_name":"v9.9.9"},"tag_name":"v0.5.0"}"#;
        assert_eq!(json_string(body, "tag_name"), Some("v0.5.0".into()));
        // A key inside another string's value must not match.
        let body = r#"{"notes":"write \"tag_name\": \"v9.9.9\"","tag_name":"v0.5.0"}"#;
        assert_eq!(json_string(body, "tag_name"), Some("v0.5.0".into()));
        // A key after a nested array must still be found.
        let body = concat!(
            r#"{"assets":[{"html_url":"https://github.com/acme/hush/releases/tag/v0.4.9"}],"#,
            r#""html_url":"https://github.com/acme/hush/releases/tag/v0.5.0"}"#
        );
        assert_eq!(
            json_string(body, "html_url"),
            Some("https://github.com/acme/hush/releases/tag/v0.5.0".into())
        );
        // Whitespace around the key and the colon is fine.
        assert_eq!(
            json_string("{ \"tag_name\" : \"v0.5.0\" }", "tag_name"),
            Some("v0.5.0".into())
        );
    }

    #[test]
    fn json_string_rejects_malformed_input() {
        // Invalid escape sequence.
        assert_eq!(json_string(r#"{"a":"\q"}"#, "a"), None);
        // Lone surrogates, and a high surrogate not followed by \u.
        assert_eq!(json_string(r#"{"a":"\uD83D"}"#, "a"), None);
        assert_eq!(json_string(r#"{"a":"\uDC00"}"#, "a"), None);
        assert_eq!(json_string(r#"{"a":"\uD83Dx"}"#, "a"), None);
        // Unterminated string.
        assert_eq!(json_string(r#"{"a":"unterminated}"#, "a"), None);
        // Unescaped control character inside a string.
        assert_eq!(json_string("{\"a\":\"ctrl\tchar\"}", "a"), None);
        // Root is not an object.
        assert_eq!(json_string("[]", "a"), None);
        assert_eq!(json_string("not json", "a"), None);
    }

    #[test]
    fn interpret_rejects_malformed_answers() {
        // Truncated body.
        assert!(interpret(r#"{"tag_name":"v0.5.0"#, "0.4.10").is_err());
        // Invalid escape inside the tag.
        assert!(interpret(r#"{"tag_name":"v0.5\uQ0"}"#, "0.4.10").is_err());
        // tag_name is not a string.
        assert!(interpret(r#"{"tag_name":123}"#, "0.4.10").is_err());
    }

    #[test]
    fn realistic_release_answer_is_interpreted() {
        // Mirrors a real /releases/latest body: top-level fields, nested
        // assets with their own urls, braces inside string values,
        // newlines and indentation.
        let body = r#"{
  "url": "https://api.github.com/repos/acme/hush/releases/12345",
  "assets_url": "https://api.github.com/repos/acme/hush/releases/12345/assets",
  "upload_url": "https://uploads.github.com/repos/acme/hush/releases/12345/assets{?name,label}",
  "html_url": "https://github.com/acme/hush/releases/tag/v0.5.0",
  "id": 12345,
  "tag_name": "v0.5.0",
  "target_commitish": "main",
  "name": "Hush 0.5.0",
  "draft": false,
  "prerelease": false,
  "created_at": "2026-05-01T12:00:00Z",
  "assets": [
    {
      "url": "https://api.github.com/repos/acme/hush/releases/assets/1",
      "browser_download_url": "https://github.com/acme/hush/releases/download/v0.5.0/hush-setup.exe",
      "name": "hush-setup.exe",
      "label": null
    }
  ],
  "tarball_url": "https://api.github.com/repos/acme/hush/tarball/v0.5.0",
  "zipball_url": "https://api.github.com/repos/acme/hush/zipball/v0.5.0"
}"#;
        assert_eq!(
            interpret(body, "0.4.10"),
            Ok(Outcome::Available {
                version: "0.5.0".into(),
                url: "https://github.com/acme/hush/releases/tag/v0.5.0".into()
            })
        );
        assert_eq!(interpret(body, "0.5.0"), Ok(Outcome::UpToDate));
    }
}
