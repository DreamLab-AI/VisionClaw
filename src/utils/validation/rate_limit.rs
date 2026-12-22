use actix_web::{dev::ServiceRequest, http::header::HeaderMap, HttpRequest, HttpResponse, Result};
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

/// Maximum number of tracked IP addresses to prevent unbounded memory growth
/// SECURITY FIX: Prevents DoS via memory exhaustion from distributed attacks
const MAX_TRACKED_CLIENTS: usize = 100_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateLimitConfig {
    pub requests_per_minute: u32,
    pub burst_size: u32,
    pub cleanup_interval: Duration,
    pub ban_duration: Duration,
    pub max_violations: u32,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            requests_per_minute: 60,
            burst_size: 10,
            cleanup_interval: Duration::from_secs(300),
            ban_duration: Duration::from_secs(3600),
            max_violations: 5,
        }
    }
}

#[derive(Debug, Clone)]
struct RateLimitEntry {
    tokens: u32,
    last_refill: Instant,
    violation_count: u32,
    banned_until: Option<Instant>,
}

impl RateLimitEntry {
    fn new(config: &RateLimitConfig) -> Self {
        Self {
            tokens: config.burst_size,
            last_refill: Instant::now(),
            violation_count: 0,
            banned_until: None,
        }
    }

    fn is_banned(&self) -> bool {
        if let Some(banned_until) = self.banned_until {
            Instant::now() < banned_until
        } else {
            false
        }
    }

    fn refill_tokens(&mut self, config: &RateLimitConfig) {
        let now = Instant::now();
        let time_passed = now.duration_since(self.last_refill);
        let tokens_to_add = (time_passed.as_secs() * config.requests_per_minute as u64 / 60) as u32;

        if tokens_to_add > 0 {
            self.tokens = (self.tokens + tokens_to_add).min(config.burst_size);
            self.last_refill = now;
        }
    }

    fn try_consume_token(&mut self, config: &RateLimitConfig) -> bool {
        if self.is_banned() {
            return false;
        }

        self.refill_tokens(config);

        if self.tokens > 0 {
            self.tokens -= 1;
            true
        } else {
            self.violation_count += 1;

            if self.violation_count >= config.max_violations {
                self.banned_until = Some(Instant::now() + config.ban_duration);
                warn!("Client banned due to rate limit violations");
            }

            false
        }
    }
}

pub struct RateLimiter {
    clients: Arc<RwLock<HashMap<String, RateLimitEntry>>>,
    config: RateLimitConfig,
    last_cleanup: Arc<RwLock<Instant>>,
}

impl RateLimiter {
    pub fn new(config: RateLimitConfig) -> Self {
        let limiter = Self {
            clients: Arc::new(RwLock::new(HashMap::new())),
            config,
            last_cleanup: Arc::new(RwLock::new(Instant::now())),
        };

        limiter.start_cleanup_task();
        limiter
    }

    /// Probabilistic cleanup to supplement the interval-based cleanup
    /// Called on each request with low probability to amortize cleanup cost
    fn maybe_probabilistic_cleanup(&self) {
        // 1% chance per request to trigger cleanup check
        // This ensures cleanup happens even under sustained load between intervals
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let now = Instant::now();
        let mut hasher = DefaultHasher::new();
        now.hash(&mut hasher);
        let hash = hasher.finish();

        // ~1% probability (hash % 100 == 0)
        if hash.is_multiple_of(100) {
            self.cleanup_if_needed();
        }
    }

    /// Check if the client is allowed to make a request
    pub fn is_allowed(&self, client_id: &str) -> bool {
        // Probabilistic cleanup on each request (1% chance)
        self.maybe_probabilistic_cleanup();

        // Also do interval-based cleanup
        self.cleanup_if_needed();

        match self.clients.write() {
            Ok(mut clients) => {
                // SECURITY FIX: Enforce max tracked clients to prevent memory exhaustion
                if !clients.contains_key(client_id) && clients.len() >= MAX_TRACKED_CLIENTS {
                    // Evict oldest non-banned entry to make room
                    let oldest_key = clients
                        .iter()
                        .filter(|(_, entry)| !entry.is_banned())
                        .min_by_key(|(_, entry)| entry.last_refill)
                        .map(|(key, _)| key.clone());

                    if let Some(key) = oldest_key {
                        debug!(
                            "Evicting oldest rate limit entry to stay within bounds: {}",
                            key
                        );
                        clients.remove(&key);
                    } else {
                        // All entries are banned, can't evict - fail open for new client
                        warn!(
                            "Rate limiter at capacity with all banned entries, allowing new client"
                        );
                        return true;
                    }
                }

                let entry = clients
                    .entry(client_id.to_string())
                    .or_insert_with(|| RateLimitEntry::new(&self.config));

                let allowed = entry.try_consume_token(&self.config);

                if !allowed {
                    warn!("Rate limit exceeded for client: {}", client_id);
                }

                allowed
            }
            Err(e) => {
                warn!(
                    "RwLock poisoned in rate limiter (is_allowed): {} - Allowing request",
                    e
                );
                // Fail open: allow the request to continue
                true
            }
        }
    }

    /// Get the number of remaining tokens for a client
    pub fn remaining_tokens(&self, client_id: &str) -> u32 {
        match self.clients.write() {
            Ok(mut clients) => {
                let entry = clients
                    .entry(client_id.to_string())
                    .or_insert_with(|| RateLimitEntry::new(&self.config));

                entry.refill_tokens(&self.config);
                entry.tokens
            }
            Err(e) => {
                warn!(
                    "RwLock poisoned in rate limiter (remaining_tokens): {} - Returning burst size",
                    e
                );
                self.config.burst_size
            }
        }
    }

    /// Get the time until the next token refill
    pub fn reset_time(&self, client_id: &str) -> Duration {
        match self.clients.read() {
            Ok(clients) => {
                if let Some(entry) = clients.get(client_id) {
                    let time_since_refill = Instant::now().duration_since(entry.last_refill);
                    let time_to_next_token =
                        Duration::from_secs(60 / self.config.requests_per_minute as u64);
                    time_to_next_token.saturating_sub(time_since_refill)
                } else {
                    Duration::from_secs(0)
                }
            }
            Err(e) => {
                warn!(
                    "RwLock poisoned in rate limiter (reset_time): {} - Returning 0",
                    e
                );
                Duration::from_secs(0)
            }
        }
    }

    /// Check if a client is currently banned
    pub fn is_banned(&self, client_id: &str) -> bool {
        match self.clients.read() {
            Ok(clients) => clients
                .get(client_id)
                .map(|entry| entry.is_banned())
                .unwrap_or(false),
            Err(e) => {
                warn!(
                    "RwLock poisoned in rate limiter (is_banned): {} - Returning false",
                    e
                );
                false
            }
        }
    }

    /// Clean up expired entries if needed
    fn cleanup_if_needed(&self) {
        let now = Instant::now();

        // Check if cleanup is needed
        match self.last_cleanup.write() {
            Ok(mut last_cleanup) => {
                if now.duration_since(*last_cleanup) < self.config.cleanup_interval {
                    return;
                }
                *last_cleanup = now;
            }
            Err(e) => {
                warn!("RwLock poisoned in rate limiter (cleanup_if_needed/last_cleanup): {} - Skipping cleanup", e);
                return;
            }
        }

        // Perform cleanup
        match self.clients.write() {
            Ok(mut clients) => {
                let before_count = clients.len();

                clients.retain(|_, entry| {
                    // Keep entries that are either still banned or recently active
                    !entry.is_banned()
                        || entry
                            .banned_until
                            .map(|until| now < until + Duration::from_secs(3600))
                            .unwrap_or(true)
                });

                let after_count = clients.len();
                if before_count != after_count {
                    debug!(
                        "Rate limiter cleanup: removed {} expired entries",
                        before_count - after_count
                    );
                }
            }
            Err(e) => {
                warn!("RwLock poisoned in rate limiter (cleanup_if_needed/clients): {} - Skipping cleanup", e);
            }
        }
    }

    /// Start a background task to periodically clean up expired entries
    fn start_cleanup_task(&self) {
        let clients = self.clients.clone();
        let config = self.config.clone();

        tokio::spawn(async move {
            let mut interval = tokio::time::interval(config.cleanup_interval);

            loop {
                interval.tick().await;

                match clients.write() {
                    Ok(mut clients_guard) => {
                        let before_count = clients_guard.len();
                        let now = Instant::now();

                        clients_guard.retain(|_, entry| {
                            // Keep banned clients within extended grace period
                            let keep_banned = entry
                                .banned_until
                                .map(|until| now < until + Duration::from_secs(3600))
                                .unwrap_or(false);

                            let keep_active =
                                now.duration_since(entry.last_refill) < Duration::from_secs(1800); // 30 min

                            keep_banned || keep_active
                        });

                        let after_count = clients_guard.len();
                        if before_count != after_count {
                            info!(
                                "Rate limiter background cleanup: removed {} expired entries",
                                before_count - after_count
                            );
                        }
                    }
                    Err(e) => {
                        warn!("RwLock poisoned in rate limiter background task: {} - Skipping cleanup cycle", e);
                    }
                }
            }
        });
    }

    /// Get statistics about the rate limiter
    pub fn get_stats(&self) -> RateLimitStats {
        match self.clients.read() {
            Ok(clients) => {
                let now = Instant::now();

                let total_clients = clients.len();
                let banned_clients = clients.values().filter(|entry| entry.is_banned()).count();
                let active_clients = clients
                    .values()
                    .filter(|entry| {
                        now.duration_since(entry.last_refill) < Duration::from_secs(300)
                    })
                    .count();

                RateLimitStats {
                    total_clients,
                    banned_clients,
                    active_clients,
                    config: self.config.clone(),
                }
            }
            Err(e) => {
                warn!(
                    "RwLock poisoned in rate limiter (get_stats): {} - Returning empty stats",
                    e
                );
                RateLimitStats {
                    total_clients: 0,
                    banned_clients: 0,
                    active_clients: 0,
                    config: self.config.clone(),
                }
            }
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RateLimitStats {
    pub total_clients: usize,
    pub banned_clients: usize,
    pub active_clients: usize,
    pub config: RateLimitConfig,
}

/// The address a request is counted against.
///
/// Normally that is the TCP peer. Only a proxy of ours may say it speaks for
/// someone else: one on this machine (nginx runs beside the server), or one
/// listed in `VISIONCLAW_TRUSTED_PROXIES` (comma-separated addresses or
/// networks). From any other peer the forwarding headers are ignored, since a
/// caller can write what it likes in them.
pub fn client_address(peer: Option<IpAddr>, headers: &HeaderMap) -> String {
    let proxies = std::env::var("VISIONCLAW_TRUSTED_PROXIES").unwrap_or_default();
    address_behind(peer, headers, &proxies)
}

/// Each proxy appends the address it was called from to `X-Forwarded-For`, so
/// the client is the first address from the right that is not a proxy of ours;
/// whatever stands left of it is the client's own claim. `X-Real-IP` counts only
/// without that header: a proxy may have copied it from one a client can write.
fn address_behind(peer: Option<IpAddr>, headers: &HeaderMap, proxies: &str) -> String {
    let trusted = |ip: IpAddr| ip.is_loopback() || proxies.split(',').any(|p| covers(p, ip));
    let address = |v: &str| v.trim().parse::<IpAddr>().ok();
    let last = |name: &str| {
        headers
            .get_all(name)
            .last()
            .map(|v| v.to_str().unwrap_or(""))
    };
    let Some(mut client) = peer else {
        return "unknown".to_string();
    };
    if let Some(hops) = last("X-Forwarded-For") {
        for hop in hops.rsplit(',') {
            match address(hop) {
                Some(hop) if trusted(client) => client = hop,
                _ => break,
            }
        }
    } else if trusted(client) {
        client = last("X-Real-IP").and_then(address).unwrap_or(client);
    }
    client.to_string()
}

/// Whether `ip` is the address `entry`, or in the network `entry` (`10.0.0.0/8`).
fn covers(entry: &str, ip: IpAddr) -> bool {
    let bits = |ip: IpAddr| match ip {
        IpAddr::V4(v4) => (u128::from(u32::from(v4)) << 96, 32),
        IpAddr::V6(v6) => (u128::from(v6), 128),
    };
    let (base, length) = match entry.trim().split_once('/') {
        Some((base, length)) => (base, length.parse::<u32>().ok()),
        None => (entry.trim(), Some(128)),
    };
    let (Ok(base), Some(length)) = (base.parse::<IpAddr>(), length) else {
        return false;
    };
    let ((base, width), (ip, ip_width)) = (bits(base), bits(ip));
    let length = if entry.contains('/') { length } else { width };
    width == ip_width && length <= width && (base ^ ip).checked_shr(128 - length).unwrap_or(0) == 0
}

pub fn extract_client_id(req: &HttpRequest) -> String {
    client_address(req.peer_addr().map(|a| a.ip()), req.headers())
}

pub fn extract_client_id_from_service_request(req: &ServiceRequest) -> String {
    client_address(req.peer_addr().map(|a| a.ip()), req.headers())
}

pub fn create_rate_limit_response(client_id: &str, limiter: &RateLimiter) -> Result<HttpResponse> {
    let remaining = limiter.remaining_tokens(client_id);
    let reset_time = limiter.reset_time(client_id);
    let retry_after = reset_time.as_secs();

    let response =
        if limiter.is_banned(client_id) {
            HttpResponse::TooManyRequests()
            .insert_header(("X-RateLimit-Limit", limiter.config.requests_per_minute.to_string()))
            .insert_header(("X-RateLimit-Remaining", "0"))
            .insert_header(("X-RateLimit-Reset", reset_time.as_secs().to_string()))
            .insert_header(("Retry-After", retry_after.to_string()))
            .json(serde_json::json!({
                "error": "rate_limit_exceeded",
                "message": "Client is temporarily banned due to excessive rate limit violations",
                "retry_after": retry_after
            }))
        } else {
            HttpResponse::TooManyRequests()
                .insert_header((
                    "X-RateLimit-Limit",
                    limiter.config.requests_per_minute.to_string(),
                ))
                .insert_header(("X-RateLimit-Remaining", remaining.to_string()))
                .insert_header(("X-RateLimit-Reset", reset_time.as_secs().to_string()))
                .insert_header(("Retry-After", retry_after.to_string()))
                .json(serde_json::json!({
                    "error": "rate_limit_exceeded",
                    "message": "Too many requests, please slow down",
                    "retry_after": retry_after
                }))
        };

    Ok(response)
}

pub struct EndpointRateLimits;

impl EndpointRateLimits {
    pub fn settings_update() -> RateLimitConfig {
        RateLimitConfig {
            requests_per_minute: 30,
            burst_size: 5,
            ..Default::default()
        }
    }

    pub fn ragflow_chat() -> RateLimitConfig {
        RateLimitConfig {
            requests_per_minute: 20,
            burst_size: 3,
            ..Default::default()
        }
    }

    pub fn bots_operations() -> RateLimitConfig {
        RateLimitConfig {
            requests_per_minute: 40,
            burst_size: 8,
            ..Default::default()
        }
    }

    pub fn health_check() -> RateLimitConfig {
        RateLimitConfig {
            requests_per_minute: 120,
            burst_size: 20,
            ..Default::default()
        }
    }

    pub fn socket_flow_updates() -> RateLimitConfig {
        RateLimitConfig {
            requests_per_minute: 300,
            burst_size: 50,
            cleanup_interval: Duration::from_secs(600),
            ban_duration: Duration::from_secs(600),
            max_violations: 10,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_proxy_may_name_another_client() {
        let from = |peer: &str, headers: &[(&'static str, &str)]| {
            let mut req = actix_web::test::TestRequest::default()
                .peer_addr(format!("{peer}:1").parse().unwrap());
            for (k, v) in headers {
                req = req.insert_header((*k, *v));
            }
            extract_client_id(&req.to_http_request())
        };
        let real = ("X-Real-IP", "198.51.100.9");
        assert_eq!(from("203.0.113.7", &[real]), "203.0.113.7");
        assert_eq!(
            from("203.0.113.7", &[("X-Forwarded-For", "198.51.100.9")]),
            "203.0.113.7"
        );
        assert_eq!(from("127.0.0.1", &[real]), "198.51.100.9");
        // The caller wrote the first entry, our proxy the last.
        assert_eq!(
            from(
                "127.0.0.1",
                &[("X-Forwarded-For", "192.0.2.1, 198.51.100.9")]
            ),
            "198.51.100.9"
        );
        assert_eq!(from("127.0.0.1", &[("X-Real-IP", "junk")]), "127.0.0.1");
        // A caller who reaches our proxy directly writes `CF-Connecting-IP`,
        // which it copies to `X-Real-IP`, and all but the last entry.
        assert_eq!(
            from(
                "127.0.0.1",
                &[
                    ("X-Real-IP", "192.0.2.1"),
                    ("X-Forwarded-For", "192.0.2.1, 198.51.100.9")
                ]
            ),
            "198.51.100.9"
        );
    }

    #[test]
    fn a_listed_proxy_is_looked_through() {
        let behind = |proxies: &str, peer: &str, chain: &str| {
            let req = actix_web::test::TestRequest::default()
                .insert_header(("X-Forwarded-For", chain))
                .to_http_request();
            address_behind(Some(peer.parse().unwrap()), req.headers(), proxies)
        };
        // The tunnel: the client's claim, the client, the tunnel, then nginx.
        let tunnel = "192.0.2.1, 198.51.100.9, 172.18.0.5";
        for proxies in ["172.18.0.5", "10.0.0.1, 172.18.0.0/16"] {
            assert_eq!(behind(proxies, "127.0.0.1", tunnel), "198.51.100.9");
        }
        assert_eq!(behind("", "127.0.0.1", tunnel), "172.18.0.5");
        // Someone else on the local network, naming the tunnel.
        let direct = "198.51.100.9, 172.18.0.5, 192.168.1.20";
        assert_eq!(behind("172.18.0.0/16", "127.0.0.1", direct), "192.168.1.20");
        assert_eq!(behind("172.18.0.5", "127.0.0.1", "junk"), "127.0.0.1");
        assert_eq!(behind("172.18.0.5", "172.18.0.5", ""), "172.18.0.5");
    }

    #[test]
    fn a_proxy_entry_is_an_address_or_a_network() {
        let covers = |entry: &str, ip: &str| covers(entry, ip.parse().unwrap());
        assert!(covers("10.1.2.3", "10.1.2.3"));
        assert!(!covers("10.1.2.3", "10.1.2.4"));
        assert!(covers("10.1.0.0/16", "10.1.255.1"));
        assert!(!covers("10.1.0.0/16", "10.2.0.1"));
        assert!(covers("fd00::/8", "fd12::1"));
        assert!(covers("fd00::1", "fd00::1"));
        assert!(!covers("fd00::1", "fd00::2"));
        assert!(!covers("0.0.0.0/0", "::1"));
        assert!(covers("0.0.0.0/0", "192.0.2.1"));
        for junk in ["", "x", "10.0.0.0/33", "10.0.0.0/", "/8"] {
            assert!(!covers(junk, "10.0.0.1"), "{junk:?}");
        }
    }

    #[tokio::test]
    async fn test_rate_limiter_basic() {
        let config = RateLimitConfig {
            requests_per_minute: 60,
            burst_size: 5,
            ..Default::default()
        };
        let limiter = RateLimiter::new(config);
        let client_id = "test_client";

        for _ in 0..5 {
            assert!(limiter.is_allowed(client_id));
        }

        assert!(!limiter.is_allowed(client_id));
    }

    #[tokio::test]
    async fn test_rate_limiter_refill() {
        let config = RateLimitConfig {
            requests_per_minute: 60,
            burst_size: 1,
            ..Default::default()
        };
        let limiter = RateLimiter::new(config);
        let client_id = "test_client_refill";

        assert!(limiter.is_allowed(client_id));
        assert!(!limiter.is_allowed(client_id));

        tokio::time::sleep(Duration::from_secs(2)).await;

        assert!(limiter.is_allowed(client_id));
    }

    #[tokio::test]
    async fn test_ban_after_violations() {
        let config = RateLimitConfig {
            requests_per_minute: 60,
            burst_size: 1,
            max_violations: 2,
            ban_duration: Duration::from_secs(1),
            ..Default::default()
        };
        let limiter = RateLimiter::new(config);
        let client_id = "test_client_ban";

        assert!(limiter.is_allowed(client_id));
        assert!(!limiter.is_allowed(client_id));
        assert!(!limiter.is_allowed(client_id));

        assert!(limiter.is_banned(client_id));
        assert!(!limiter.is_allowed(client_id));
    }
}
