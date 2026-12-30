//! The method EM of `PROTOCOL-debian.md` section 4: cosine of two embeddings.
//!
//! A [`Model`] turns texts into vectors; [`Vectors`] keeps them by text, each
//! distinct text embedded once. Nothing here knows which pairs are linked.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::io::Write as _;
use std::process::{Command, Stdio};

use rayon::prelude::*;
use sha2::{Digest, Sha256};

use crate::text::text_tokens;

/// The registered model, its revision and the length of its vectors.
pub const MODEL: &str = "bge-m3";
/// See [`MODEL`].
pub const REVISION: &str = "73a15ad29ab604f3bdc31601849a9defe86d563f";
/// See [`MODEL`].
pub const DIMENSIONS: usize = 1_024;
/// Most texts in one request.
const BATCH: usize = 32;
/// Characters of a text that are read (deviation D1).
pub const LONGEST: usize = 6_000;

/// The part of a text that the model gets.
fn cut(text: &str) -> &str {
    text.char_indices()
        .nth(LONGEST)
        .map_or(text, |(at, _)| &text[..at])
}

/// Split texts, shortest first, into requests. The memory of one grows with the
/// number of its texts and the square of the longest: none needs more than one text of
/// [`LONGEST`] characters, since the service is shared and ends the model when the
/// graphics card is full.
fn requests<'a>(texts: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut all: Vec<Vec<&str>> = Vec::new();
    for &text in texts {
        let long = text.chars().count();
        match all.last_mut() {
            Some(last)
                if last.len() < BATCH && (last.len() + 1) * long * long <= LONGEST * LONGEST =>
            {
                last.push(text);
            }
            _ => all.push(vec![text]),
        }
    }
    all
}

/// What turns texts into vectors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Model {
    /// The registered model on a local service, by the address of its API.
    Service(String),
    /// The stand-in of section 6: a fixed random projection of the token counts.
    StandIn,
}

/// The service failed, or is not the registered model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed(String);

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no embeddings: {}", self.0)
    }
}

impl std::error::Error for Failed {}

/// One call of `curl`, never through a proxy. `body` is posted if there is one.
fn call(url: &str, body: Option<&str>) -> Result<serde_json::Value, Failed> {
    let failed = |e: String| Failed(e);
    let mut curl = Command::new("curl");
    curl.args(["-sS", "--fail", "--noproxy", "*", "--max-time", "300"]);
    if body.is_some() {
        curl.args([
            "-H",
            "content-type: application/json",
            "--data-binary",
            "@-",
        ]);
    }
    let mut child = curl
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| failed(format!("curl: {e}")))?;
    let mut input = child.stdin.take().expect("a pipe was asked for");
    if let Some(body) = body {
        input
            .write_all(body.as_bytes())
            .map_err(|e| failed(e.to_string()))?;
    }
    drop(input);
    let out = child
        .wait_with_output()
        .map_err(|e| failed(e.to_string()))?;
    if !out.status.success() {
        return Err(failed(format!("curl ended with {}", out.status)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| failed(e.to_string()))
}

impl Model {
    /// Check that the service holds the registered revision.
    ///
    /// # Errors
    /// [`Failed`] if it does not, or does not answer.
    pub fn check(&self) -> Result<(), Failed> {
        let Self::Service(address) = self else {
            return Ok(());
        };
        let models = call(&format!("{address}/v1/models"), None)?;
        let ours = models["data"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m["id"] == MODEL);
        match ours.map(|m| m["model_revision"].as_str()) {
            Some(Some(REVISION)) => Ok(()),
            other => Err(Failed(format!("{MODEL} has revision {other:?}"))),
        }
    }

    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Failed> {
        let Self::Service(address) = self else {
            return Ok(texts.iter().map(|text| stand_in(text)).collect());
        };
        let body = serde_json::json!({"model": MODEL, "input": texts}).to_string();
        let answer = call(&format!("{address}/v1/embeddings"), Some(&body))?;
        let mut vectors = vec![Vec::new(); texts.len()];
        for row in answer["data"].as_array().into_iter().flatten() {
            let at = row["index"].as_u64().unwrap_or(u64::MAX) as usize;
            let numbers = row["embedding"].as_array().into_iter().flatten();
            let numbers = numbers.filter_map(|x| x.as_f64().map(|x| x as f32));
            *vectors
                .get_mut(at)
                .ok_or_else(|| Failed("an answer without a text".into()))? = numbers.collect();
        }
        let whole = |v: &Vec<f32>| v.len() == DIMENSIONS && v.iter().all(|x| x.is_finite());
        if vectors.iter().all(whole) {
            Ok(vectors)
        } else {
            Err(Failed("a vector is missing or short".into()))
        }
    }
}

/// Each token has 256 signs from its SHA-256, weighted by `1 + ln(count)`.
fn stand_in(text: &str) -> Vec<f32> {
    let mut counts: HashMap<String, u32> = HashMap::new();
    for token in text_tokens(text) {
        *counts.entry(token).or_insert(0) += 1;
    }
    let mut counts: Vec<(String, u32)> = counts.into_iter().collect();
    counts.sort_unstable();
    let mut sum = vec![0.0_f64; 256];
    for (token, count) in counts {
        let weight = 1.0 + f64::from(count).ln();
        for (i, x) in sum.iter_mut().enumerate() {
            let byte = Sha256::digest(token.as_bytes())[i / 8];
            *x += if byte >> (i % 8) & 1 == 1 {
                weight
            } else {
                -weight
            };
        }
    }
    sum.into_iter().map(|x| x as f32).collect()
}

/// Vectors by text, scaled to length 1. The empty text has none.
#[derive(Debug, Clone, Default)]
pub struct Vectors(HashMap<String, Vec<f64>>);

impl Vectors {
    /// Embed every distinct text that is not blank.
    ///
    /// # Errors
    /// [`Failed`] if the model gives no whole answer.
    pub fn new(model: &Model, texts: BTreeSet<String>) -> Result<Self, Failed> {
        let texts: Vec<String> = texts.into_iter().filter(|t| !t.trim().is_empty()).collect();
        // Texts of like length together, so that little of a request is padding.
        let mut order: Vec<&String> = texts.iter().collect();
        order.sort_by_key(|t| (cut(t).chars().count(), *t));
        let short: Vec<&str> = order.iter().map(|t| cut(t)).collect();
        let requests = requests(&short);
        let found = match model {
            // One at a time: others use the service too.
            Model::Service(_) => requests
                .iter()
                .map(|r| model.embed(r))
                .collect::<Result<Vec<_>, _>>(),
            Model::StandIn => requests
                .par_iter()
                .map(|r| model.embed(r))
                .collect::<Result<Vec<_>, _>>(),
        }?;
        let unit = |v: Vec<f32>| -> Vec<f64> {
            let v: Vec<f64> = v.into_iter().map(f64::from).collect();
            let length = v.iter().map(|x| x * x).sum::<f64>().sqrt();
            v.into_iter()
                .map(|x| if length > 0.0 { x / length } else { 0.0 })
                .collect()
        };
        let vectors = found.into_iter().flatten().map(unit);
        Ok(Self(order.into_iter().cloned().zip(vectors).collect()))
    }

    /// Number of distinct texts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// SHA-256 over the texts in order, each as its own SHA-256 and its vector.
    #[must_use]
    pub fn digest(&self) -> String {
        let mut texts: Vec<_> = self.0.iter().collect();
        texts.sort_unstable_by_key(|(text, _)| *text);
        let mut all = Sha256::new();
        for (text, vector) in texts {
            all.update(Sha256::digest(text.as_bytes()));
            for x in vector {
                all.update(x.to_le_bytes());
            }
        }
        crate::hex(&all.finalize())
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The cosine to 6 decimals; 0 if either text is blank.
    ///
    /// # Panics
    /// If a text that is not blank was not embedded.
    #[must_use]
    pub fn cosine(&self, a: &str, b: &str) -> f64 {
        if a.trim().is_empty() || b.trim().is_empty() {
            return 0.0;
        }
        let of = |text: &str| self.0.get(text).expect("every text was embedded");
        let dot: f64 = of(a).iter().zip(of(b)).map(|(x, y)| x * y).sum();
        (dot * 1e6).round() / 1e6 + 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_request_is_too_large_and_no_text_is_lost() {
        let long = "x".repeat(9_000);
        let texts: Vec<String> = (1..200).map(|n| "é".repeat(n * 40)).collect();
        let mut texts: Vec<&str> = texts.iter().map(|t| cut(t)).collect();
        texts.push(cut(&long));
        let made = requests(&texts);
        for request in &made {
            let longest = request.iter().map(|t| t.chars().count()).max().unwrap();
            assert!(request.len() <= BATCH);
            assert!(request.len() * longest * longest <= LONGEST * LONGEST);
        }
        assert_eq!(made.concat(), texts);
    }

    #[test]
    fn cosines_by_text() {
        let texts = ["red green blue", "blue green red", "stone water", " "];
        let texts: BTreeSet<String> = texts.map(str::to_owned).into();
        let vectors = Vectors::new(&Model::StandIn, texts).unwrap();
        assert_eq!(vectors.len(), 3);
        assert_eq!(vectors.cosine("red green blue", "blue green red"), 1.0);
        assert!(vectors.cosine("red green blue", "stone water").abs() < 0.3);
        assert_eq!(vectors.cosine("stone water", " "), 0.0);
    }
}
