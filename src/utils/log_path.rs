//! What a log may keep of a request's address.
//!
//! An address under `/api/candidates` names a question about two pages (ADR-2280, point 9). A log is
//! not reached by an erasure, so no line of it has such an address: neither the request log nor a
//! line about a refused signature, which quotes the address that was signed. That is so whether or
//! not the experiment is on, because a client may still ask.

use std::borrow::Cow;

use actix_web::middleware::Logger;
use once_cell::sync::Lazy;
use regex::Regex;

/// The scope of the candidate routes, segment by segment.
const CANDIDATES: [&str; 2] = ["api", "candidates"];

/// The part of a path that the router takes for [`CANDIDATES`]: it decodes percent-escapes, and any
/// letter can be written as one. Escaped slashes and repeated ones lead nowhere, but what follows
/// them can be an identifier all the same.
static SCOPE: Lazy<String> = Lazy::new(|| {
    let segments = CANDIDATES.map(|segment| {
        let letters = segment
            .bytes()
            .map(|b| format!("(?:{}|%{b:02x})", b as char));
        format!("(?:/|%2f)+{}", letters.collect::<String>())
    });
    format!("(?i){}", segments.concat())
});

/// An address of a candidate route in a text, up to the next space or quotation mark.
static ADDRESS: Lazy<Regex> =
    Lazy::new(|| Regex::new(&format!(r#"{}(?:[/?#%][^\s"]*)?"#, *SCOPE)).expect("made of letters"));

/// The request log: one line for each request, and none for the candidate routes.
#[must_use]
pub fn request_log() -> Logger {
    Logger::default().exclude_regex(format!("{}(?:[/%]|$)", SCOPE.replacen("(?i)", "(?i)^", 1)))
}

/// `text` for a log line: a path, a URL, or a sentence that has some. An address of a candidate
/// route is cut down to the one that all of them have.
#[must_use]
pub fn for_log(text: &str) -> Cow<'_, str> {
    ADDRESS.replace_all(text, "/api/candidates")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "urn:visionclaw:candidate:sha256-12-0123456789ab";

    /// Every way of writing `/api/candidates` that the router, or a reader of the log, takes for it.
    fn scopes() -> Vec<String> {
        let all: String = "candidates".bytes().map(|b| format!("%{b:02X}")).collect();
        vec![
            "/api/candidates".into(),
            "/api/%63andidates".into(),
            "/%61pi/c%61ndidates".into(),
            format!("/api/{all}"),
            "//api//candidates".into(),
            "/api%2Fcandidates".into(),
        ]
    }

    #[test]
    fn an_address_of_a_candidate_route_is_cut_down() {
        for scope in scopes() {
            for rest in [
                String::new(),
                format!("/{ID}"),
                format!("/{ID}/verdicts?n=1"),
                format!("?after={ID}"),
                format!("%2F{ID}"),
            ] {
                let path = format!("{scope}{rest}");
                assert_eq!(for_log(&path), "/api/candidates", "{path}");
                let said =
                    format!("signed for https://a.example:3001{path}, asked for {path} \"x\"");
                let cut = for_log(&said);
                assert!(!cut.contains(ID), "{cut}");
                assert!(cut.starts_with("signed for https://a.example:3001/api/candidates"));
                assert!(cut.ends_with(" \"x\""), "{cut}");
            }
        }
    }

    #[test]
    fn everything_else_is_kept() {
        for text in [
            "/api/graph/data?limit=5",
            "/api/candidatez/x",
            "/candidates/x",
            "URL mismatch: expected http://localhost/api/health, got /x",
        ] {
            assert_eq!(for_log(text), text);
        }
    }

    /// The development proxy keeps a log of its own, by the decoded path.
    #[test]
    fn the_development_proxy_leaves_out_the_same_requests() {
        let conf = include_str!("../../nginx.dev.conf");
        let pattern = conf
            .lines()
            .find_map(|line| line.trim().strip_prefix("\"~*")?.split_once("\" "))
            .filter(|(_, rest)| rest.trim() == "0;")
            .expect("the entry of the map $may_be_logged")
            .0;
        let pattern = Regex::new(&format!("(?i){pattern}")).unwrap();
        for path in [
            "/api/candidates".to_string(),
            format!("/api/candidates/{ID}/verdicts"),
            format!("//api//candidates/{ID}"),
        ] {
            assert!(pattern.is_match(&path), "{path}");
        }
        for path in ["/api/candidatez", "/api/graph/data", "/api/health", "/"] {
            assert!(!pattern.is_match(path), "{path}");
        }
    }
}
