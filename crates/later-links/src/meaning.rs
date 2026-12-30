//! The method EM: cosine of two embeddings.
//!
//! A [`Model`] turns texts into vectors; [`Vectors`] keeps them in a file by the
//! SHA-256 of the text, so that work cut short is not lost. Nothing here knows
//! which pairs are linked.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};

use rayon::prelude::*;
use sha2::{Digest, Sha256};

use coanalysis::text::text_tokens;

/// The registered model, its revision and the length of its vectors.
pub const MODEL: &str = "bge-m3";
/// See [`MODEL`].
pub const REVISION: &str = "73a15ad29ab604f3bdc31601849a9defe86d563f";
/// See [`MODEL`].
pub const DIMENSIONS: usize = 1_024;
/// Most texts in one request.
const BATCH: usize = 32;
/// Characters of a text that are read .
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
    /// A stand-in for tests: a fixed random projection of the token counts.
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

/// Each token has signs from the SHA-256 of it and a number, weighted by `1 + ln(count)`.
fn stand_in(text: &str) -> Vec<f32> {
    let mut counts: HashMap<String, u32> = HashMap::new();
    for token in text_tokens(text) {
        *counts.entry(token).or_insert(0) += 1;
    }
    let mut counts: Vec<(String, u32)> = counts.into_iter().collect();
    counts.sort_unstable();
    let mut sum = vec![0.0_f64; DIMENSIONS];
    for (token, count) in counts {
        let weight = 1.0 + f64::from(count).ln();
        let digests: Vec<_> = (0..DIMENSIONS.div_ceil(256))
            .map(|n| Sha256::digest(format!("{n}|{token}")))
            .collect();
        for (i, x) in sum.iter_mut().enumerate() {
            let byte = digests[i / 256][i % 256 / 8];
            *x += if byte >> (i % 8) & 1 == 1 {
                weight
            } else {
                -weight
            };
        }
    }
    sum.into_iter().map(|x| x as f32).collect()
}

type Key = [u8; 32];

fn key(text: &str) -> Key {
    Sha256::digest(cut(text)).into()
}

/// Vectors by text, scaled to length 1.
#[derive(Debug, Clone, Default)]
pub struct Vectors(HashMap<Key, Vec<f64>>);

impl Vectors {
    /// Embed the texts that `file` does not hold yet, adding each answer to it.
    ///
    /// # Errors
    /// [`Failed`] if the model gives no whole answer, or the file cannot be used.
    pub fn make(model: &Model, texts: &BTreeSet<String>, file: &Path) -> Result<(), Failed> {
        let failed = |e: std::io::Error| Failed(e.to_string());
        let have = if file.exists() {
            Self::load(file)?
        } else {
            Self::default()
        };
        let mut left: Vec<&str> = texts.iter().map(|t| cut(t)).collect();
        left.retain(|t| !t.trim().is_empty() && !have.0.contains_key(&key(t)));
        // Texts of like length together, so that little of a request is padding.
        left.sort_by_key(|t| (t.chars().count(), *t));
        left.dedup();
        let requests = requests(&left);
        let mut options = std::fs::OpenOptions::new();
        let mut out = options
            .create(true)
            .append(true)
            .open(file)
            .map_err(failed)?;
        // One at a time: others use the service too.
        for request in &requests {
            let mut bytes = Vec::new();
            for (text, vector) in request.iter().zip(model.embed(request)?) {
                bytes.extend(key(text));
                bytes.extend(vector.iter().flat_map(|x| x.to_le_bytes()));
            }
            out.write_all(&bytes).map_err(failed)?;
        }
        Ok(())
    }

    /// Read the vectors of a file.
    ///
    /// # Errors
    /// [`Failed`] if it cannot be read or does not end with a whole vector.
    pub fn load(file: &Path) -> Result<Self, Failed> {
        let failed = |e: std::io::Error| Failed(e.to_string());
        let mut bytes = Vec::new();
        let mut open = std::fs::File::open(file).map_err(failed)?;
        open.read_to_end(&mut bytes).map_err(failed)?;
        let row = 32 + 4 * DIMENSIONS;
        if bytes.len() % row != 0 {
            return Err(Failed("the file of vectors is cut short".into()));
        }
        let rows = bytes.par_chunks(row).map(|row| {
            let (key, numbers) = row.split_at(32);
            let numbers = numbers.chunks(4);
            let vector: Vec<f64> = numbers
                .map(|b| f64::from(f32::from_le_bytes(b.try_into().expect("four bytes"))))
                .collect();
            let length = vector.iter().map(|x| x * x).sum::<f64>().sqrt();
            let unit = vector
                .into_iter()
                .map(|x| if length > 0.0 { x / length } else { 0.0 });
            (Key::try_from(key).expect("32 bytes"), unit.collect())
        });
        Ok(Self(rows.collect()))
    }

    /// Number of texts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The vector of a text; `None` if it is blank.
    ///
    /// # Panics
    /// If a text that is not blank was not embedded.
    #[must_use]
    pub fn of(&self, text: &str) -> Option<&[f64]> {
        let blank = text.trim().is_empty();
        (!blank).then(|| &self.0.get(&key(text)).expect("every text was embedded")[..])
    }
}

/// The cosine to 6 decimals; 0 if either text is blank.
#[must_use]
pub fn cosine(a: Option<&[f64]>, b: Option<&[f64]>) -> f64 {
    let (Some(a), Some(b)) = (a, b) else {
        return 0.0;
    };
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    (dot * 1e6).round() / 1e6 + 0.0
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
        let file = std::env::temp_dir().join(format!("vectors-{}", std::process::id()));
        // In two goes, as after a break.
        let first = texts.iter().take(2).cloned().collect();
        Vectors::make(&Model::StandIn, &first, &file).unwrap();
        Vectors::make(&Model::StandIn, &texts, &file).unwrap();
        let vectors = Vectors::load(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(vectors.len(), 3);
        let cosine = |a, b| cosine(vectors.of(a), vectors.of(b));
        assert_eq!(cosine("red green blue", "blue green red"), 1.0);
        assert!(cosine("red green blue", "stone water").abs() < 0.3);
        assert_eq!(cosine("stone water", " "), 0.0);
    }
}
