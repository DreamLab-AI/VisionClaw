//! A listing through the Contents API skips a folder it cannot read, so it
//! counts as incomplete (ADR-2040). A proxy on the loopback address that refuses
//! every connection stands in for a Trees API that fails; nothing leaves the
//! machine.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::services::corpus_source::GitHubSource;
use visionclaw_server::services::corpus_source::CorpusSource;
use visionclaw_server::services::github::content_enhanced::EnhancedContentAPI;
use visionclaw_server::services::github::{GitHubClient, GitHubConfig};

#[tokio::test]
async fn a_listing_by_the_fallback_counts_as_incomplete() {
    let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", proxy.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = asked.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = proxy.accept().await.unwrap();
            let mut request = [0u8; 4096];
            let n = stream.read(&mut request).await.unwrap_or(0);
            let text = String::from_utf8_lossy(&request[..n]).into_owned();
            log.lock()
                .unwrap()
                .push(text.lines().next().unwrap_or_default().into());
            let refusal = b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n";
            let _ = stream.write_all(refusal).await;
        }
    });
    for var in ["NO_PROXY", "no_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::remove_var(var);
    }
    for var in ["HTTPS_PROXY", "https_proxy"] {
        std::env::set_var(var, &address);
    }
    // A name that does not exist: if the proxy were passed by, this shows it
    // before anything is asked of GitHub.
    let probe = reqwest::Client::new().get("https://corpus.invalid/").send();
    assert!(probe.await.is_err());
    assert_eq!(
        asked.lock().unwrap().drain(..).collect::<Vec<_>>(),
        ["CONNECT corpus.invalid:443 HTTP/1.1"]
    );

    let config = GitHubConfig {
        token: "test-token".into(),
        owner: "o".into(),
        repo: "r".into(),
        base_path: "knowledge".into(),
        base_paths: vec!["knowledge".into()],
        branch: "main".into(),
        rate_limit: false,
        version: "v3".into(),
    };
    let settings = Arc::new(tokio::sync::RwLock::new(AppFullSettings::default()));
    let client = GitHubClient::new(config, settings).await.unwrap();
    let source = GitHubSource::new(Arc::new(EnhancedContentAPI::new(Arc::new(client))));

    assert_eq!(source.incomplete_listings(), 0);
    assert!(source.list_pages().await.is_err());
    assert_eq!(source.incomplete_listings(), 1);
    assert_eq!(
        asked.lock().unwrap().len(),
        2,
        "the Trees API, then the Contents API"
    );
}
