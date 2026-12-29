//! Final review of co-analysis, J1 (ADR-2280, point 9): no address of a candidate route gets into
//! the log of the server, because the log is still there after the candidate has been erased.
//!
//! A test of its own process: it takes the process's logger.

use std::sync::{Mutex, OnceLock};

use actix_web::{test, web, App, HttpResponse};
use nostr_sdk::prelude::Keys;
use visionclaw_server::middleware::{PublicDemoGuard, RbacGate, SignedBody};
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::utils::log_path;
use visionclaw_server::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};

const ID: &str = "urn:visionclaw:candidate:sha256-12-0123456789ab";

/// Every line at `info` and above, and `debug` of this server's own code.
struct Heard(Mutex<Vec<String>>);

impl log::Log for Heard {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        let own = record.target().starts_with("visionclaw");
        if own || record.level() <= log::Level::Info {
            let line = format!("{} {}", record.target(), record.args());
            self.0.lock().unwrap().push(line);
        }
    }
    fn flush(&self) {}
}

fn heard() -> &'static Heard {
    static HEARD: OnceLock<&'static Heard> = OnceLock::new();
    HEARD.get_or_init(|| {
        let heard: &'static Heard = Box::leak(Box::new(Heard(Mutex::default())));
        log::set_logger(heard).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
        heard
    })
}

fn header(keys: &Keys, url: &str, method: &str, body: Option<&str>) -> String {
    let config = Nip98Config {
        url: url.into(),
        method: method.into(),
        body: body.map(str::to_string),
    };
    build_auth_header(&generate_nip98_token(keys, &config).unwrap())
}

#[actix_web::test]
async fn no_line_of_the_log_has_the_address_of_a_candidate() {
    std::env::set_var("PUBLIC_DEMO", "read-only");
    let nostr = web::Data::new(NostrService::new());
    let app = App::new()
        .app_data(nostr)
        .service(
            web::scope("/api")
                .wrap(PublicDemoGuard::from_env())
                .wrap(RbacGate::from_env())
                .default_service(web::to(HttpResponse::Ok)),
        )
        .wrap(SignedBody)
        .wrap(log_path::request_log());
    let app = test::init_service(app).await;
    heard().0.lock().unwrap().clear();

    let keys = Keys::generate();
    for (scope, logged) in [
        ("/api/candidates", false),
        ("/api/%63andidates", false),
        ("//api/candidates", false),
        ("/api/candidatez", true),
    ] {
        let path = format!("{scope}/{ID}/verdicts?n=1");
        let list = format!("{scope}?after={ID}");
        let here = format!("http://localhost:8080{path}");
        let another = format!("http://localhost:8080{list}");
        let ask = |method: &str, path: &str, signed: Option<String>| {
            let method = actix_web::http::Method::from_bytes(method.as_bytes()).unwrap();
            let request = test::TestRequest::with_uri(path).method(method);
            match signed {
                Some(signed) => request.insert_header(("Authorization", signed)),
                None => request,
            }
        };
        let requests = [
            ask("GET", &path, None),
            ask("GET", &list, None),
            ask("POST", &path, None),
            // Signed as it should be, for another address, with another body, and not at all.
            ask("GET", &path, Some(header(&keys, &here, "GET", None))),
            ask("POST", &path, Some(header(&keys, &here, "POST", None))),
            ask("GET", &path, Some(header(&keys, &another, "GET", None))),
            ask("POST", &path, Some(header(&keys, &here, "POST", Some("a")))).set_payload("b"),
            ask("POST", &path, Some("Nostr bm8=".into())),
        ];
        for request in requests {
            let _ = test::try_call_service(&app, request.to_request()).await;
        }
        let lines = std::mem::take(&mut *heard().0.lock().unwrap());
        let with_it: Vec<_> = lines.iter().filter(|line| line.contains(ID)).collect();
        if logged {
            // The same requests to a path nobody hides: this is what would have been there.
            for about in ["\"GET /api", "mismatch", "differs from its signature"] {
                let found = with_it.iter().any(|line| line.contains(about));
                assert!(found, "{about}: {lines:#?}");
            }
        } else {
            assert!(with_it.is_empty(), "{with_it:#?}");
            let of_requests = |line: &&String| line.starts_with("actix_web::middleware::logger");
            assert_eq!(lines.iter().filter(of_requests).count(), 0, "{lines:#?}");
        }
    }
}
