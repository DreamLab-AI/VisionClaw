//! The public random value that the seed depends on (`PROTOCOL-MODEL-SCREEN.md`
//! section 4): one round of the drand network "quicknet", which does not exist when
//! the rules and the code are pushed.
//!
//! The signature of a round is checked by the crate `drand_core` against the public
//! key written here. Nothing in this file does cryptography of its own.

use drand_core::beacon::ApiBeacon;
use drand_core::chain::{ChainInfo, ChainOptions, ChainVerification};
use drand_core::HttpClient;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::Error;
use crate::hex;

/// The chain "quicknet", by the hash that names it.
pub const CHAIN: &str = "52db9ba70e0cc0f6eaf7803dd07447a1f5477735fd3f661792ba94600c84e971";
/// Its public key.
const KEY: &str = "83cf0f2896adee7eb8b5f01fcad3912212c437e0073e911fb90022d3e760183c8c4b450b6a0a6c\
3ac6a5776a2d1064510d1fec758c921cc22b0e17e63aaf4bcb5ed66304de9cf809bd274ca73bab4af5a6e9c76a4bc09e76\
eae8991ef5ece45a";
/// The hash of the group that runs it.
const GROUP: &str = "f477d5c89f21a17c863a7f937c6a6d15859414d2be09cd448d4279af331c5d3e";
/// Its first second, since 1970.
const GENESIS: u64 = 1_692_803_367;
/// Seconds between two rounds.
const PERIOD: u64 = 3;
/// Seconds from the registering commit to the round: 6 hours.
pub const DELAY: u64 = 6 * 60 * 60;
/// Public relays, run by different operators.
const RELAYS: [&str; 4] = [
    "https://api.drand.sh",
    "https://drand.cloudflare.com",
    "https://api2.drand.sh",
    "https://api3.drand.sh",
];
/// Relays that must agree.
const AGREEING: usize = 2;

/// The second at which a round is due.
#[must_use]
pub fn due(round: u64) -> u64 {
    GENESIS + (round - 1) * PERIOD
}

/// The first round at or after a second.
#[must_use]
pub fn first_round(second: u64) -> u64 {
    second.saturating_sub(GENESIS).div_ceil(PERIOD) + 1
}

/// One round, as the freeze holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beacon {
    /// The chain hash.
    pub chain: String,
    /// The number of the round.
    pub round: u64,
    /// Its value.
    pub randomness: String,
    /// The signature that the value comes from.
    pub signature: String,
}

fn chain_info() -> ChainInfo {
    let info = json!({"public_key": KEY, "period": PERIOD, "genesis_time": GENESIS,
        "hash": CHAIN, "groupHash": GROUP, "schemeID": "bls-unchained-g1-rfc9380",
        "metadata": {"beaconID": "quicknet"}});
    serde_json::from_value(info).expect("a chain that is written here")
}

impl Beacon {
    /// Check that the value belongs to this round of the chain: the signature by the
    /// chain's key, and the value as its hash.
    ///
    /// # Errors
    /// [`Error::Beacon`].
    pub fn check(&self) -> Result<(), Error> {
        let bad = |why: &str| Error::Beacon(why.to_owned());
        if self.chain != CHAIN {
            return Err(bad("another chain"));
        }
        let value = json!({"round": self.round, "randomness": self.randomness,
            "signature": self.signature});
        let beacon: ApiBeacon =
            serde_json::from_value(value).map_err(|_| bad("a round that cannot be read"))?;
        match beacon.verify(chain_info()) {
            Ok(true) => Ok(()),
            _ => Err(bad("the signature does not hold")),
        }
    }

    /// Fetch a round from two relays that agree, each of them checked.
    ///
    /// # Errors
    /// [`Error::Beacon`] if the round is not out yet, too few relays answer, or two
    /// differ.
    pub fn fetch(round: u64, now: u64) -> Result<Self, Error> {
        if now < due(round) {
            let at = crate::run::utc(due(round));
            return Err(Error::Beacon(format!("round {round} is due at {at}")));
        }
        let mut found = Vec::new();
        for relay in RELAYS {
            if found.len() < AGREEING {
                found.extend(Self::from_relay(relay, round));
            }
        }
        agreed(&found)
    }

    fn from_relay(relay: &str, round: u64) -> Option<Self> {
        let info = chain_info();
        let chain = ChainVerification::new(Some(info.hash()), Some(info.public_key()));
        let options = ChainOptions::new(true, true, Some(chain));
        let client = HttpClient::new(&format!("{relay}/{CHAIN}"), Some(options)).ok()?;
        let beacon = client.get(round).ok()?;
        let beacon = Self {
            chain: CHAIN.to_owned(),
            round: beacon.round(),
            randomness: hex(&beacon.randomness()),
            signature: hex(&beacon.signature()),
        };
        beacon.check().ok()?;
        (beacon.round == round).then_some(beacon)
    }
}

/// The one value that enough relays gave.
fn agreed(found: &[Beacon]) -> Result<Beacon, Error> {
    if found.len() < AGREEING {
        return Err(Error::Beacon(format!(
            "{} of {AGREEING} relays gave the round",
            found.len()
        )));
    }
    if found.iter().any(|beacon| beacon != &found[0]) {
        return Err(Error::Beacon("two relays differ".into()));
    }
    Ok(found[0].clone())
}

/// The master seed: the first 8 bytes, big-endian, of the SHA-256 of
/// `<question>|<registering commit>|<code>|<round>|<value>`. There is no other way to
/// set it.
#[must_use]
pub fn master(question: &str, commit: &str, code: &str, beacon: &Beacon) -> u64 {
    use sha2::{Digest, Sha256};
    let text = format!(
        "{question}|{commit}|{code}|{}|{}",
        beacon.round, beacon.randomness
    );
    let digest = Sha256::digest(text);
    u64::from_be_bytes(digest[..8].try_into().expect("eight of 32 bytes"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::QUESTION;

    /// Round 1,000 as every relay gives it.
    fn round() -> Beacon {
        Beacon {
            chain: CHAIN.into(),
            round: 1_000,
            randomness: "fe290beca10872ef2fb164d2aa4442de4566183ec51c56ff3cd603d930e54fdd".into(),
            signature: "b44679b9a59af2ec876b1a6b1ad52ea9b1615fc3982b19576350f93447cb1125e342b73a\
                        8dd2bacbe47e4b6b63ed5e39"
                .into(),
        }
    }

    #[test]
    fn a_true_round_holds_and_a_changed_one_does_not() {
        round().check().unwrap();
        let mut other = round();
        other.round = 1_001;
        assert!(other.check().is_err(), "another round");
        let mut other = round();
        other.randomness.replace_range(..2, "ff");
        assert!(other.check().is_err(), "another value");
        let mut other = round();
        other.signature.replace_range(90.., "aaaaaa");
        assert!(other.check().is_err(), "another signature");
        let mut other = round();
        other.chain.replace_range(..2, "00");
        assert!(other.check().is_err(), "another chain");
    }

    #[test]
    fn rounds_are_numbered_by_time() {
        assert_eq!(due(1), GENESIS);
        for second in GENESIS..GENESIS + 20 {
            let round = first_round(second);
            assert!(due(round) >= second);
            assert!(round == 1 || due(round - 1) < second);
        }
    }

    #[test]
    fn a_round_that_is_not_out_is_refused_without_asking() {
        let why = Beacon::fetch(1_000, due(1_000) - 1)
            .unwrap_err()
            .to_string();
        assert!(why.contains("is due at 2023-08-23T"), "{why}");
    }

    #[test]
    #[ignore = "asks the public relays"]
    fn the_relays_give_the_known_round() {
        assert_eq!(Beacon::fetch(1_000, due(1_000)).unwrap(), round());
        for relay in RELAYS {
            assert_eq!(Beacon::from_relay(relay, 1_000), Some(round()), "{relay}");
        }
        assert!(Beacon::fetch(u64::from(u32::MAX) * 4, u64::MAX).is_err());
    }

    #[test]
    fn relays_must_agree() {
        assert!(agreed(&[round()]).is_err());
        assert_eq!(agreed(&[round(), round()]).unwrap(), round());
        let mut other = round();
        other.randomness.replace_range(..2, "00");
        assert!(agreed(&[round(), other]).is_err());
    }

    #[test]
    fn the_seed_follows_from_the_commit_the_code_and_the_round() {
        let seed = master(QUESTION, "c", "d", &round());
        // printf 'coanalysis-model-screen-1|c|d|1000|fe29…4fdd' | sha256sum
        assert_eq!(seed, 0x52e2_37c1_51f8_2511);
        assert_ne!(seed, master(QUESTION, "d", "d", &round()));
        assert_ne!(seed, master(QUESTION, "c", "c", &round()));
        let mut later = round();
        later.round += 1;
        assert_ne!(seed, master(QUESTION, "c", "d", &later));
    }
}
