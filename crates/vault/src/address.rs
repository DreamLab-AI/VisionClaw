//! Keeps the addresses of the relay and the forum out of what the tool prints.
//!
//! Either address can carry a user name, a password or a key. A message names the
//! setting instead, and keeps the reason it gives. Nothing here touches what is
//! sent, signed or stored: only text on its way to a person or a log. The one text
//! that is signed, the reason in a proposal's page check, is a message of this tool.

use regex::{Captures, Regex};

/// How a message names the relay.
pub const RELAY: &str = "the relay (--relay or VAULT_RELAY_URL)";

/// What stands in a text for the relay's address.
const RELAY_ADDRESS: &str = "<--relay or VAULT_RELAY_URL>";
/// What stands in a text for the forum's address.
const FORUM_ADDRESS: &str = "<--forum-api or FORUM_API_URL>";
/// What stands in a text for an address that is neither.
const OTHER_ADDRESS: &str = "<another address>";
/// The names of the settings, which stay as they are whatever an address holds.
const SETTINGS: [&str; 4] = ["--relay", "VAULT_RELAY_URL", "--forum-api", "FORUM_API_URL"];
/// A value of the query is looked for on its own from this length: a shorter one is
/// as likely a word or a number of the message. A password is always looked for.
const SHORTEST_VALUE: usize = 4;
/// The same for a user name and a part of the path, where names like `relay` and
/// `api` are common.
const SHORTEST_NAME: usize = 8;

/// The addresses a command was given, to be taken out of its output.
#[derive(Clone)]
pub struct Addresses {
    /// The authority of each address, and what stands for it.
    known: Vec<(String, &'static str)>,
    /// Each address as it was given, any other address, or a part of one that is known.
    found: Regex,
    /// The same without the parts: addresses only.
    whole: Regex,
    /// The text of each known part, and what stands for it.
    parts: Vec<(String, &'static str)>,
}

/// The pieces of `scheme://user:password@host:port/path?query#fragment`.
struct Pieces<'a> {
    scheme: &'a str,
    userinfo: &'a str,
    host_and_port: &'a str,
    path: &'a str,
    query: &'a str,
}

fn pieces(address: &str) -> Option<Pieces<'_>> {
    let (scheme, rest) = address.split_once("://")?;
    let rest = rest.split('#').next().unwrap_or(rest);
    let (authority, tail) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let (userinfo, host_and_port) = authority.rsplit_once('@').unwrap_or(("", authority));
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    Some(Pieces {
        scheme,
        userinfo,
        host_and_port,
        path,
        query,
    })
}

/// `address` as the URL library writes it, which is how other libraries repeat it:
/// `127.1` is `127.0.0.1` there, and a name in another script is in ASCII.
fn normalised(address: &str) -> Option<String> {
    let url = ureq::get(address).request_url().ok()?;
    Some(url.as_url().to_string())
}

/// `text` with its `%XX` read, as often as there are any: an address inside an
/// address is escaped once more.
fn unescaped(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    loop {
        let (mut read, mut at) = (Vec::with_capacity(bytes.len()), 0);
        while at < bytes.len() {
            let digit = |n: usize| char::from(*bytes.get(at + n)?).to_digit(16);
            match (bytes[at], digit(1), digit(2)) {
                (b'%', Some(high), Some(low)) => {
                    read.push(u8::try_from(high * 16 + low).unwrap_or(b'%'));
                    at += 3;
                }
                (byte, ..) => {
                    read.push(byte);
                    at += 1;
                }
            }
        }
        if read.len() == bytes.len() {
            return String::from_utf8_lossy(&read).into_owned();
        }
        bytes = read;
    }
}

/// The host and the port without its default, in lower case, and whether it is a
/// websocket's: a relay and a forum can be one host.
fn authority(address: &str) -> Option<String> {
    let normalised = normalised(address);
    let p = pieces(normalised.as_deref().unwrap_or(address))?;
    let scheme = p.scheme.to_ascii_lowercase();
    let (kind, port) = match scheme.as_str() {
        "ws" => ("ws", ":80"),
        "wss" => ("ws", ":443"),
        "http" => ("http", ":80"),
        "https" => ("http", ":443"),
        _ => return None,
    };
    let at = p.host_and_port.to_ascii_lowercase();
    Some(format!("{kind} {}", at.strip_suffix(port).unwrap_or(&at)))
}

/// The host without its port.
fn host(host_and_port: &str) -> &str {
    match host_and_port.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => host_and_port,
    }
}

/// The texts that give `address` away: itself, and its parts that can be told from
/// other words, as they are written and with their `%XX` read.
fn parts_of(address: &str) -> Vec<String> {
    let mut parts = vec![address.trim_end_matches('/').to_owned()];
    if let Some(p) = pieces(address) {
        let (user, password) = p.userinfo.split_once(':').unwrap_or((p.userinfo, ""));
        parts.extend([p.userinfo, password, p.query].map(str::to_owned));
        // A host of one label is a word like any other; with its port it is not.
        let hosts = [p.host_and_port, host(p.host_and_port)];
        let hosts = hosts.into_iter().filter(|host| host.contains(['.', ':']));
        let values = p.query.split('&');
        let values = values.map(|pair| pair.split_once('=').map_or(pair, |(_, value)| value));
        let values = values.filter(|value| value.len() >= SHORTEST_VALUE);
        let path = Some(p.path).filter(|path| path.trim_matches('/').len() >= SHORTEST_NAME);
        let names = p.path.split('/').chain([user]);
        let names = names.filter(|name| name.len() >= SHORTEST_NAME);
        let texts = hosts.chain(values).chain(path).chain(names);
        parts.extend(texts.map(str::to_owned));
    }
    let read: Vec<_> = parts.iter().map(|part| unescaped(part)).collect();
    parts.extend(read);
    parts
}

/// `text` as a pattern that does not match inside a longer word.
fn whole(text: &str) -> String {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let edge = |c| if word(c) { r"\b" } else { "" };
    let (before, after) = (edge(text.chars().next()), edge(text.chars().last()));
    format!("{before}{}{after}", regex::escape(text))
}

impl Addresses {
    /// The addresses of `relay` and `forum`, as given to the command.
    ///
    /// # Panics
    /// Never: the pattern is made of escaped text.
    #[must_use]
    pub fn new(relay: Option<&str>, forum: Option<&str>) -> Self {
        let mut known = Vec::new();
        let mut parts: Vec<(String, &'static str)> = Vec::new();
        for (given, name) in [(relay, RELAY_ADDRESS), (forum, FORUM_ADDRESS)] {
            let Some(given) = given.map(str::trim).filter(|g| !g.is_empty()) else {
                continue;
            };
            known.extend(authority(given).map(|at| (at, name)));
            for address in [Some(given.to_owned()), normalised(given)] {
                let texts = address.iter().flat_map(|address| parts_of(address));
                parts.extend(texts.map(|part| (part, name)));
            }
        }
        parts.retain(|(part, _)| !part.is_empty());
        // The longest first: a pattern takes the first of its alternatives that fits.
        parts.sort_by_key(|(part, _)| std::cmp::Reverse(part.len()));
        let (addresses, rest): (Vec<_>, Vec<_>) =
            parts.iter().partition(|(part, _)| part.contains("://"));
        // An address goes on to the next space or quote; a password may hold a `'`.
        let tail = r#"[^\s"'<>`]*"#;
        let any = format!(r#"(?i:\b(?:wss?|https?)://(?:[^\s"<>`/?#]*@)?{tail})"#);
        // What names a setting comes first, and is not changed.
        let named = [RELAY, RELAY_ADDRESS, FORUM_ADDRESS, OTHER_ADDRESS];
        let mut patterns: Vec<String> = named
            .iter()
            .chain(&SETTINGS)
            .map(|name| regex::escape(name))
            .chain(addresses.iter().map(|(part, _)| whole(part) + tail))
            .chain([any])
            .collect();
        let pattern = |all: &[String]| Regex::new(&all.join("|")).expect("escaped text");
        let addresses_only = pattern(&patterns);
        patterns.extend(rest.iter().map(|(part, _)| whole(part)));
        Self {
            known,
            found: pattern(&patterns),
            whole: addresses_only,
            parts,
        }
    }

    /// `text` without the addresses given to the command, or the parts of them that
    /// can be told from other words. Any other address stays, unless it carries a user
    /// or repeats a part of a known one: a forum can send the caller elsewhere with both.
    #[must_use]
    pub fn hide(&self, text: &str) -> String {
        self.replace(&self.found, text, false)
    }

    /// `text` without whole addresses, for what is signed and published: a known one, and
    /// any other that [`Self::hide`] would take out. Single words stay. Whoever knows the
    /// sentence could tell from a word that is missing what the password is.
    #[must_use]
    pub fn hide_whole(&self, text: &str) -> String {
        self.replace(&self.whole, text, false)
    }

    /// `text` without any address: for words that a relay sent.
    #[must_use]
    pub fn hide_all(&self, text: &str) -> String {
        self.replace(&self.found, text, true)
    }

    fn replace(&self, pattern: &Regex, text: &str, others: bool) -> String {
        let named = |found: &Captures<'_>| {
            let found = &found[0];
            let settings = [RELAY, RELAY_ADDRESS, FORUM_ADDRESS, OTHER_ADDRESS];
            if settings.contains(&found) || SETTINGS.contains(&found) {
                return found.to_owned();
            }
            if let Some((_, name)) = self.parts.iter().find(|(part, _)| part == found) {
                return (*name).to_owned();
            }
            // What ends a sentence or closes a bracket is not the address's.
            let address = found.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
            let at = authority(address);
            let known = self
                .known
                .iter()
                .find(|(known, _)| Some(known) == at.as_ref());
            // One that no library can read is known by the text it was given as.
            let given = || {
                let mut parts = self.parts.iter();
                parts.find(|(part, _)| part.contains("://") && address.starts_with(part.as_str()))
            };
            match known.or_else(given) {
                Some((_, name)) => format!("{name}{}", &found[address.len()..]),
                None if others || self.repeats_a_part(found) || self.repeats_a_part(address) => {
                    format!("{OTHER_ADDRESS}{}", &found[address.len()..])
                }
                None => found.to_owned(),
            }
        };
        pattern.replace_all(text, named).into_owned()
    }

    /// Whether `address` has a user name or a password, or a part of a known address
    /// anywhere in it, however escaped, or the start of one at its end: a long address
    /// is cut before it comes here.
    fn repeats_a_part(&self, address: &str) -> bool {
        let cut = |address: &str, part: &str| {
            let mut starts = (SHORTEST_VALUE..part.len()).filter_map(|n| part.get(..n));
            starts.any(|start| address.ends_with(start))
        };
        let read = unescaped(address);
        [address, read.as_str()].iter().any(|address| {
            pieces(address).is_some_and(|p| !p.userinfo.is_empty())
                || self
                    .parts
                    .iter()
                    .any(|(part, _)| address.contains(part.as_str()) || cut(address, part))
        })
    }

    /// Hides the addresses in the texts of `value` that give a reason or name a
    /// source: the fields `reason`, `note` and `events`, at any depth. Names, ids and
    /// codes, which a script reads, stay as they are.
    pub fn hide_in(&self, value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                for (name, field) in fields {
                    match field {
                        serde_json::Value::String(text)
                            if ["reason", "note", "events"].contains(&name.as_str()) =>
                        {
                            *text = self.hide(text);
                        }
                        field => self.hide_in(field),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(|item| self.hide_in(item)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const AT_RELAY: &str = "wss://made-up-user:made-up-pass@relay.example:4443/v1?key=made-up-key";
    const AT_FORUM: &str = "https://other-user:other-pass@forum.example/?key=other-key";

    fn both() -> Addresses {
        Addresses::new(Some(AT_RELAY), Some(AT_FORUM))
    }

    #[test]
    fn an_address_is_replaced_by_its_setting_and_the_reason_stays() {
        for (text, hidden) in [
            (
                format!("connecting to {AT_RELAY}: refused"),
                "connecting to <--relay or VAULT_RELAY_URL>: refused",
            ),
            // Without its user, with another path, in capitals, with a default port.
            (
                "GET https://forum.example/api/x?offset=0: timeout".to_owned(),
                "GET <--forum-api or FORUM_API_URL>: timeout",
            ),
            (
                "url (HTTPS://FORUM.example:443/api), status 401".to_owned(),
                "url (<--forum-api or FORUM_API_URL>), status 401",
            ),
            (
                format!("'{AT_FORUM}' is refused"),
                "'<--forum-api or FORUM_API_URL>' is refused",
            ),
            (
                "relay.example:4443 did not answer; relay.example is down".to_owned(),
                "<--relay or VAULT_RELAY_URL> did not answer; <--relay or VAULT_RELAY_URL> is down",
            ),
            (
                "bad key made-up-key for made-up-user (made-up-pass)".to_owned(),
                "bad key <--relay or VAULT_RELAY_URL> for <--relay or VAULT_RELAY_URL> \
                 (<--relay or VAULT_RELAY_URL>)",
            ),
        ] {
            assert_eq!(both().hide(&text), hidden);
            assert_eq!(both().hide_all(&text), hidden);
        }
    }

    #[test]
    fn a_host_that_the_url_library_rewrites_is_recognised() {
        for (given, repeated) in [
            ("127.1:8787", "127.0.0.1:8787"),
            ("0x7f.1:8787", "127.0.0.1:8787"),
            ("127.0.0.1:08787", "127.0.0.1:8787"),
            ("b\u{fc}cher.example:8787", "xn--bcher-kva.example:8787"),
            ("%66orum.example:8787", "forum.example:8787"),
            ("FORUM.example:8787", "forum.example:8787"),
        ] {
            let forum = format!("http://user:pass@{given}/?key=token");
            let addresses = Addresses::new(None, Some(&forum));
            for text in [
                format!("GET http://user:pass@{repeated}/api?x=1: refused"),
                format!("GET http://{repeated}/api: refused"),
                format!("GET {forum}: refused"),
            ] {
                let said = addresses.hide(&text);
                assert_eq!(
                    said, "GET <--forum-api or FORUM_API_URL>: refused",
                    "{given}"
                );
            }
            let bare = addresses.hide(&format!("no answer from {repeated}"));
            assert!(!bare.contains("8787"), "{given}: {bare}");
        }
        let forum = Addresses::new(None, Some("https://user:pass@forum.example:0443/"));
        assert_eq!(
            forum.hide("GET https://user:pass@forum.example/api: refused"),
            "GET <--forum-api or FORUM_API_URL>: refused"
        );
    }

    #[test]
    fn another_address_that_repeats_a_part_is_hidden() {
        let forum = Addresses::new(None, Some("https://user:p%40ss@forum.example/?key=token"));
        for other in [
            "https://login.example/?next=token",
            "https://user:x@login.example/",
            "https://user@login.example/",
            "https://login.example/p%40ss",
            "https://login.example/p@ss",
            "https://login.example/?next=https%3A%2F%2Fuser%3Ap%2540ss%40elsewhere.example",
            "https://login.example/?next=https%3A%2F%2Fforum.example%2Fapi",
            "https://login.example/?key=t%6Fken",
        ] {
            assert_eq!(
                forum.hide(&format!("a redirect to {other}; not followed")),
                "a redirect to <another address>; not followed",
                "{other}"
            );
        }
        let quoted = Addresses::new(None, Some("https://user:pa'ss@forum.example/"));
        assert_eq!(
            quoted.hide("'https://user:pa'ss@login.example/' is refused"),
            "'<another address>' is refused"
        );
        // Cut in the middle of the key.
        assert_eq!(
            both().hide("a redirect to https://login.example/?next=other-k; not followed"),
            "a redirect to <another address>; not followed"
        );
        let plain = "a redirect to https://login.example/; not followed";
        assert_eq!(forum.hide(plain), plain);
    }

    #[test]
    fn the_name_of_a_setting_is_never_changed() {
        for word in [
            "relay",
            "VAULT_RELAY_URL",
            "or",
            "the",
            "--relay",
            "another",
        ] {
            let relay = format!("ws://{word}:{word}@relay.example/{word}?key={word}");
            let addresses = Addresses::new(Some(&relay), Some("https://forum:api@forum.example"));
            for text in [
                RELAY,
                RELAY_ADDRESS,
                FORUM_ADDRESS,
                OTHER_ADDRESS,
                "FORUM_API_URL",
                "--forum-api",
            ] {
                assert_eq!(addresses.hide(text), text, "{word}");
            }
            let once = addresses.hide_all(&format!("connecting to {relay}: refused"));
            assert_eq!(once, "connecting to <--relay or VAULT_RELAY_URL>: refused");
            assert_eq!(addresses.hide(&once), once, "{word}");
        }
        // A short user name is a word of the message; a password is not.
        let short = Addresses::new(Some("ws://relay:event@relay.example"), None);
        assert_eq!(
            short.hide("relay rejected the event"),
            "relay rejected the <--relay or VAULT_RELAY_URL>"
        );
    }

    #[test]
    fn a_signed_text_loses_whole_addresses_and_no_word() {
        let sentence = "the forum's decisions could not be read: GET {}: the answer is no JSON";
        for user in [
            "made-up-user:made-up-pass",
            "decisions:answer",
            "forum:read",
        ] {
            for host in ["127.1:8787", "forum.example"] {
                let given = format!("http://{user}@{host}/decisions?key=answer");
                let forum = Addresses::new(None, Some(&given));
                for repeated in [given.clone(), normalised(&given).unwrap()] {
                    assert_eq!(
                        forum.hide_whole(&sentence.replace("{}", &repeated)),
                        sentence.replace("{}", FORUM_ADDRESS)
                    );
                }
                for other in [
                    "https://a:b@else.example/",
                    "https://else.example/?k=answer",
                ] {
                    assert_eq!(
                        forum.hide_whole(&sentence.replace("{}", other)),
                        sentence.replace("{}", OTHER_ADDRESS)
                    );
                }
            }
        }
    }

    #[test]
    fn another_address_goes_only_from_the_words_of_a_relay() {
        let text = "see https://help.example/auth, or urn:ngm:class:x";
        assert_eq!(both().hide(text), text);
        assert_eq!(
            both().hide_all(text),
            "see <another address>, or urn:ngm:class:x"
        );
    }

    #[test]
    fn one_host_with_two_services_is_told_apart() {
        let one = Addresses::new(Some("ws://127.0.0.1:7777"), Some("http://127.0.0.1:8787/"));
        assert_eq!(
            one.hide("ws://127.0.0.1:7777/ and http://127.0.0.1:8787/api"),
            "<--relay or VAULT_RELAY_URL> and <--forum-api or FORUM_API_URL>"
        );
    }

    #[test]
    fn words_of_a_message_are_not_taken_for_parts_of_an_address() {
        // A service name as the host, and short values.
        let plain = Addresses::new(Some("ws://relay:7777/v1?v=1"), None);
        let text = "relay rejected the event: 1 of 401";
        assert_eq!(plain.hide_all(text), text);
        assert_eq!(
            plain.hide("relay:7777 is down"),
            "<--relay or VAULT_RELAY_URL> is down"
        );
        assert_eq!(Addresses::new(None, None).hide(text), text);
    }

    #[test]
    fn an_address_that_is_none_is_hidden_as_it_was_given() {
        let odd = Addresses::new(None, Some("made-up pass"));
        assert_eq!(
            odd.hide("FORUM_API_URL 'made-up pass' is refused"),
            "FORUM_API_URL '<--forum-api or FORUM_API_URL>' is refused"
        );
    }

    #[test]
    fn only_the_reasons_of_a_report_are_changed() {
        let mut report = json!({
            "page": AT_FORUM,
            "reason": format!("GET {AT_FORUM}: refused"),
            "needs_person": [{ "case_id": "made-up-pass", "reason": AT_RELAY }],
            "events": null,
        });
        both().hide_in(&mut report);
        assert_eq!(
            report,
            json!({
                "page": AT_FORUM,
                "reason": "GET <--forum-api or FORUM_API_URL>: refused",
                "needs_person": [{ "case_id": "made-up-pass", "reason": "<--relay or VAULT_RELAY_URL>" }],
                "events": null,
            })
        );
    }
}
