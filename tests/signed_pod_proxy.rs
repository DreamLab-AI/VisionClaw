//! Public pod URLs are signed before nginx rewrites them (ADR-2274).
#[test]
fn signed_pod_routes_preserve_the_port_and_original_uri() {
    for (name, config) in [
        ("dev", include_str!("../nginx.dev.conf")),
        ("production", include_str!("../nginx.production.conf")),
    ] {
        for path in ["/solid/", "/solid/.notifications", "/pods/"] {
            let location = format!("location ^~ {path} {{");
            let mut blocks = config.split(&location);
            let block = blocks
                .nth(1)
                .unwrap_or_else(|| panic!("{name}: missing {path}"));
            assert!(blocks.next().is_none(), "{name}: duplicate {path}");
            let block = block.split_once("\n        }").unwrap().0;
            for (header, expected) in [
                ("X-Forwarded-Host", "$http_host;"),
                ("X-Forwarded-URI", "$request_uri;"),
            ] {
                let values: Vec<_> = block
                    .lines()
                    .map(|line| line.split('#').next().unwrap().split_whitespace())
                    .filter_map(|mut words| {
                        (words.next() == Some("proxy_set_header")
                            && words.next()?.eq_ignore_ascii_case(header))
                        .then(|| words.next().unwrap_or_default())
                    })
                    .collect();
                assert_eq!(values, [expected], "{name} {path} {header}");
            }
        }
    }
}
