//! "Check for updates": one HTTPS request to the GitHub releases API, made
//! only when the user clicks the button. Hush never checks on its own.

use serde::{
    de::{self, MapAccess, Visitor},
    Deserialize,
};
use serde_json::Value;
use std::{cmp::Ordering, collections::HashSet, sync::mpsc};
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
/// Response-size contract: a larger body is rejected, both while it is
/// being downloaded (early abort) and in `decode_body`. Nesting depth is
/// bounded by serde_json's own recursion limit (128 levels), enforced
/// while parsing.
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

/// The two fields Hush reads from a GitHub release answer. `html_url`
/// keeps its wire type: it is only required — and only validated as a
/// GitHub URL — when the tag is actually newer. An up-to-date answer
/// with a missing, null or non-string `html_url` is still valid
/// (pre-PR contract; PR #1 review finding 1).
struct ReleaseAnswer {
    tag_name: String,
    html_url: Option<Value>,
}

impl<'de> Deserialize<'de> for ReleaseAnswer {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AnswerVisitor;

        impl<'de> Visitor<'de> for AnswerVisitor {
            type Value = ReleaseAnswer;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a GitHub release object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                // Every top-level key is tracked, so a duplicate — even one
                // spelled with escapes, e.g. "\u0074ag_name" — is rejected
                // instead of silently winning.
                let mut seen = HashSet::new();
                let mut tag_name: Option<String> = None;
                let mut html_url: Option<Value> = None;
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.clone()) {
                        return Err(de::Error::custom(format!("duplicate field `{key}`")));
                    }
                    match key.as_str() {
                        "tag_name" => {
                            tag_name = Some(map.next_value::<String>()?);
                        }
                        "html_url" => {
                            html_url = Some(map.next_value::<Value>()?);
                        }
                        // Unknown fields are consumed as `Value`, not
                        // skipped with `IgnoredAny`: in the locked serde_json
                        // (1.0.157) IgnoredAny neither validates surrogate
                        // escapes inside unknown strings nor applies the
                        // recursion limit, which would let documents through
                        // that a real parser rejects (PR #1 review finding 2).
                        // `Value` restores both, and keeps validating the
                        // full grammar of skipped values.
                        _ => {
                            map.next_value::<Value>()?;
                        }
                    }
                }
                let tag_name = tag_name.ok_or_else(|| de::Error::missing_field("tag_name"))?;
                Ok(ReleaseAnswer { tag_name, html_url })
            }
        }

        deserializer.deserialize_map(AnswerVisitor)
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
    // The whole document is parsed and validated first: truncated bodies,
    // malformed values in fields Hush never reads, trailing garbage and
    // duplicate keys are all rejected before any field is trusted.
    let answer: ReleaseAnswer =
        serde_json::from_str(body).map_err(|_| "Unexpected answer from GitHub.")?;
    if !is_newer(&answer.tag_name, current) {
        return Ok(Outcome::UpToDate);
    }
    // A newer release must point at a GitHub release page. Up-to-date
    // answers never get here, so their html_url may be missing, null or
    // of any type (PR #1 review finding 1).
    match answer.html_url {
        Some(Value::String(url)) if url.starts_with("https://github.com/") => {
            Ok(Outcome::Available {
                version: answer.tag_name.trim_start_matches(['v', 'V']).to_string(),
                url,
            })
        }
        _ => Err("Unexpected answer from GitHub.".into()),
    }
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
        decode_body(body)
    }
}

/// Strict UTF-8 decode of the response body, capped at `MAX_BODY`. A body
/// that is too large or not valid UTF-8 is rejected rather than silently
/// mangled with replacement characters (PR #1 review findings 3 and 4).
fn decode_body(bytes: Vec<u8>) -> Result<String, String> {
    if bytes.len() > MAX_BODY {
        return Err("Unexpected answer from GitHub.".to_string());
    }
    String::from_utf8(bytes).map_err(|_| "Unexpected answer from GitHub.".to_string())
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
    fn release_answer_decodes_escapes() {
        // \uXXXX in tag_name decodes before the version comparison.
        let body = r#"{"tag_name":"v0\u002E5.0","html_url":"https://github.com/acme/hush"}"#;
        assert_eq!(
            interpret(body, "0.4.10"),
            Ok(Outcome::Available {
                version: "0.5.0".to_string(),
                url: "https://github.com/acme/hush".to_string(),
            })
        );
        // \/ and \u002F both decode to "/".
        let body = r#"{"tag_name":"v0.5.0","html_url":"https:\u002F\u002Fgithub.com\u002Facme\u002Fhush"}"#;
        assert_eq!(
            interpret(body, "0.4.10"),
            Ok(Outcome::Available {
                version: "0.5.0".to_string(),
                url: "https://github.com/acme/hush".to_string(),
            })
        );
        // A surrogate pair inside a field Hush reads decodes too — the
        // decoded outcome is asserted, not just success.
        let body = r#"{"tag_name":"v0.5.0","html_url":"https://github.com/a/\uD83D\uDE00b"}"#;
        assert_eq!(
            interpret(body, "0.4.10"),
            Ok(Outcome::Available {
                version: "0.5.0".to_string(),
                url: "https://github.com/a/\u{1F600}b".to_string(),
            })
        );
    }

    #[test]
    fn only_top_level_fields_are_read() {
        let expected = Ok(Outcome::Available {
            version: "0.5.0".to_string(),
            url: "https://github.com/acme/hush".to_string(),
        });
        // A "tag_name" inside a nested object must not match.
        let body = r#"{"release":{"tag_name":"v9.9.9"},"tag_name":"v0.5.0","html_url":"https://github.com/acme/hush"}"#;
        assert_eq!(interpret(body, "0.4.10"), expected);
        // A key inside another string's value must not match.
        let body = r#"{"notes":"write \"tag_name\": \"v9.9.9\"","tag_name":"v0.5.0","html_url":"https://github.com/acme/hush"}"#;
        assert_eq!(interpret(body, "0.4.10"), expected);
        // A key after a nested array must still be found.
        let body = r#"{"assets":[{"name":"v9.9.9"}],"tag_name":"v0.5.0","html_url":"https://github.com/acme/hush"}"#;
        assert_eq!(interpret(body, "0.5.0"), Ok(Outcome::UpToDate));
        // Whitespace around keys and colons is fine.
        let body = r#"{ "tag_name" : "v0.5.0" , "html_url" : "https://github.com/acme/hush" }"#;
        assert_eq!(interpret(body, "0.4.10"), expected);
    }

    #[test]
    fn body_must_be_valid_utf8() {
        // Valid text passes through untouched.
        assert_eq!(
            decode_body("héllo → 😀".as_bytes().to_vec()),
            Ok("héllo → 😀".to_string())
        );
        // Invalid bytes are rejected, not replaced with U+FFFD (PR #1 finding 4).
        assert!(decode_body(vec![0x68, 0x69, 0xFF]).is_err());
        // Truncated multi-byte sequence.
        assert!(decode_body(vec![0xE2, 0x82]).is_err());
        // Overlong encoding of '/'.
        assert!(decode_body(vec![0xC0, 0x80]).is_err());
    }

    #[test]
    fn interpret_rejects_malformed_answers() {
        // Truncated body: the closing brace is missing.
        assert!(interpret(r#"{"tag_name":"v0.5.0"#, "0.4.10").is_err());
        // Invalid escape inside the tag.
        assert!(interpret(r#"{"tag_name":"v0.5\uQ0"}"#, "0.4.10").is_err());
        // tag_name is not a string.
        assert!(interpret(r#"{"tag_name":123}"#, "0.4.10").is_err());
        // Lone surrogate.
        assert!(interpret(r#"{"tag_name":"v\uD83D"}"#, "0.4.10").is_err());
        // High surrogate not followed by a low one.
        assert!(interpret(r#"{"tag_name":"\uD83Dx"}"#, "0.4.10").is_err());
        // Unterminated string.
        assert!(interpret(r#"{"tag_name":"unterminated}"#, "0.4.10").is_err());
        // Unescaped control character inside a string.
        assert!(interpret("{\"tag_name\":\"ctrl\tchar\"}", "0.4.10").is_err());
        // Root is not an object.
        assert!(interpret("[]", "0.4.10").is_err());
        assert!(interpret("not json", "0.4.10").is_err());
        // Trailing garbage after a complete object.
        assert!(interpret(r#"{"tag_name":"v0.5.0"} trailing"#, "0.4.10").is_err());
        // Trailing garbage with BOTH required fields present, so the
        // rejection cannot be a missing-URL artifact.
        assert!(interpret(
            r#"{"tag_name":"v2.0.0","html_url":"https://github.com/o/r"} trailing"#,
            "1.3.0"
        )
        .is_err());
        // Missing required field.
        assert!(interpret(r#"{"html_url":"https://github.com/a/b"}"#, "0.4.10").is_err());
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

    // --- PR #1 review regressions: all must be Err ---
    #[test]
    fn repro_finding_1_truncated_document() {
        // Reviewer case: missing closing brace after a complete field string.
        assert!(interpret(r#"{"tag_name":"v1.3.0""#, "1.3.0").is_err());
    }

    #[test]
    fn repro_finding_1_truncated_newer_answer() {
        // Newer tag with complete, valid html_url, missing outer brace.
        assert!(interpret(
            r#"{"tag_name":"v2.0.0","html_url":"https://github.com/o/r""#,
            "1.3.0"
        )
        .is_err());
    }

    #[test]
    fn repro_finding_1_malformed_suffix() {
        // Complete valid fields, then a later field with an invalid escape.
        assert!(interpret(
            r#"{"tag_name":"v2.0.0","html_url":"https://github.com/o/r","notes":"bad \q"}"#,
            "1.3.0"
        )
        .is_err());
    }

    #[test]
    fn repro_finding_2_skipped_value_grammar() {
        // Reviewer cases: malformed values before the release fields.
        assert!(interpret(r#"{"x":[},"tag_name":"v1.3.0"}"#, "1.3.0").is_err());
        assert!(interpret(r#"{"x":[1 2],"tag_name":"v1.3.0"}"#, "1.3.0").is_err());
        assert!(interpret(r#"{"x":,"tag_name":"v1.3.0"}"#, "1.3.0").is_err());
    }

    #[test]
    fn repro_finding_3_duplicate_fields() {
        // Reviewer case: wrong-type/string duplicate via an escaped key.
        assert!(interpret(
            r#"{"tag_name":false,"\u0074ag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
            "1.3.0"
        )
        .is_err());
        // string/string duplicate — rejected AS a duplicate, not for an
        // incidental reason.
        assert!(interpret(
            r#"{"tag_name":"v1.0.0","tag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
            "1.3.0"
        )
        .is_err());
        assert!(parse_reason(r#"{"tag_name":"v1.0.0","tag_name":"v2.0.0"}"#)
            .contains("duplicate field `tag_name`"));
        // Duplicate spelled with a \u0074 escape decodes to the same key.
        assert!(interpret(
            r#"{"tag_name":"v1.0.0","\u0074ag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
            "1.3.0"
        )
        .is_err());
        // A duplicate of a field Hush never reads is still rejected.
        assert!(interpret(
            r#"{"x":1,"x":2,"tag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
            "1.3.0"
        )
        .is_err());
    }

    /// The serde_json error for a body parsed straight into `ReleaseAnswer`.
    /// Negative tests use it to assert they fail for the intended reason.
    fn parse_reason(body: &str) -> String {
        match serde_json::from_str::<ReleaseAnswer>(body) {
            Ok(_) => panic!("expected the document to be rejected"),
            Err(err) => err.to_string(),
        }
    }

    #[test]
    fn url_is_only_required_for_newer_releases() {
        // Older or current releases are UpToDate even when html_url is
        // missing, null or of the wrong type (PR #1 review finding 1).
        assert_eq!(
            interpret(r#"{"tag_name":"v1.3.0"}"#, "1.3.0"),
            Ok(Outcome::UpToDate)
        );
        assert_eq!(
            interpret(r#"{"tag_name":"v1.3.0","html_url":null}"#, "1.3.0"),
            Ok(Outcome::UpToDate)
        );
        assert_eq!(
            interpret(r#"{"tag_name":"v1.3.0","html_url":123}"#, "1.3.0"),
            Ok(Outcome::UpToDate)
        );
        assert_eq!(
            interpret(
                r#"{"tag_name":"v1.3.0","html_url":{"nested":true}}"#,
                "1.3.0"
            ),
            Ok(Outcome::UpToDate)
        );
        // An escaped tag still compares correctly.
        assert_eq!(
            interpret(r#"{"tag_name":"v1\u002E3.0"}"#, "1.3.0"),
            Ok(Outcome::UpToDate)
        );
        // A newer release still requires a valid GitHub URL.
        assert!(interpret(r#"{"tag_name":"v2.0.0"}"#, "1.3.0").is_err());
        assert!(interpret(r#"{"tag_name":"v2.0.0","html_url":null}"#, "1.3.0").is_err());
        assert!(interpret(r#"{"tag_name":"v2.0.0","html_url":123}"#, "1.3.0").is_err());
        assert!(interpret(
            r#"{"tag_name":"v2.0.0","html_url":"https://evil.example/x"}"#,
            "1.3.0"
        )
        .is_err());
        // Positive control: newer + valid URL decodes to the exact outcome.
        assert_eq!(
            interpret(
                r#"{"tag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
                "1.3.0"
            ),
            Ok(Outcome::Available {
                version: "2.0.0".into(),
                url: "https://github.com/o/r".into()
            })
        );
    }

    #[test]
    fn unknown_fields_are_fully_validated() {
        // Reviewer case: a lone surrogate inside a nested unknown value,
        // with BOTH required fields present so the rejection cannot be a
        // missing-URL artifact.
        assert!(interpret(
            r#"{"x":[{"k":"\uD800"}],"tag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
            "1.3.0"
        )
        .is_err());
        // Lone surrogate in a top-level unknown string value.
        assert!(interpret(
            r#"{"x":"\uDE00","tag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
            "1.3.0"
        )
        .is_err());
        // Lone surrogate in a nested unknown member name.
        assert!(interpret(
            r#"{"x":{"\uDE00":1},"tag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
            "1.3.0"
        )
        .is_err());
        // Lone surrogate in a top-level unknown member name.
        assert!(interpret(
            r#"{"\uDE00":1,"tag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
            "1.3.0"
        )
        .is_err());
        // Positive control: the same shape with valid content decodes.
        assert_eq!(
            interpret(
                r#"{"x":[{"k":"v"}],"tag_name":"v2.0.0","html_url":"https://github.com/o/r"}"#,
                "1.3.0"
            ),
            Ok(Outcome::Available {
                version: "2.0.0".into(),
                url: "https://github.com/o/r".into()
            })
        );
        // Reason level: the surrogate escapes are what reject the documents.
        assert!(parse_reason(r#"{"x":[{"k":"\uD800"}]}"#).contains("hex escape"));
        assert!(parse_reason(r#"{"x":{"\uDE00":1}}"#).contains("lone leading surrogate"));
    }

    #[test]
    fn response_size_and_nesting_limits() {
        // Size cap: exactly at the limit is fine, one byte over is not.
        assert!(decode_body(vec![b'x'; MAX_BODY]).is_ok());
        assert!(decode_body(vec![b'x'; MAX_BODY + 1]).is_err());
        // Nesting: serde_json's recursion limit (128) rejects deep
        // documents even when they are far below the size cap.
        let deep = "[".repeat(200) + &"]".repeat(200);
        assert!(interpret(
            &format!(
                "{{\"x\":{deep},\"tag_name\":\"v2.0.0\",\"html_url\":\"https://github.com/o/r\"}}"
            ),
            "1.3.0"
        )
        .is_err());
        assert!(parse_reason(&format!("{{\"x\":{deep}}}")).contains("recursion limit exceeded"));
        // Positive control: moderate nesting is fine.
        let shallow = "[".repeat(50) + &"]".repeat(50);
        assert_eq!(
            interpret(
                &format!("{{\"x\":{shallow},\"tag_name\":\"v2.0.0\",\"html_url\":\"https://github.com/o/r\"}}"),
                "1.3.0"
            ),
            Ok(Outcome::Available {
                version: "2.0.0".into(),
                url: "https://github.com/o/r".into()
            })
        );
    }

    #[test]
    fn negative_tests_fail_for_the_intended_reason() {
        // Each malformed document is rejected for the reason it embodies,
        // not for an incidental schema error.
        assert!(parse_reason(r#"{"tag_name":"v0.5.0""#).contains("EOF"));
        assert!(parse_reason(r#"{"tag_name":"v0.5.0"} trailing"#).contains("trailing characters"));
        assert!(parse_reason(r#"{"tag_name":"v0.5\uQ0"}"#).contains("invalid escape"));
        assert!(parse_reason(r#"{"tag_name":"v\uD83D"}"#).contains("unexpected end of hex escape"));
        assert!(parse_reason(r#"{"tag_name":"\uDE00"}"#).contains("lone leading surrogate"));
        assert!(parse_reason(r#"{"html_url":"https://github.com/a/b"}"#)
            .contains("missing field `tag_name`"));
        assert!(parse_reason(r#"{"tag_name":123}"#).contains("invalid type"));
        assert!(parse_reason("[]").contains("invalid type"));
    }
}
