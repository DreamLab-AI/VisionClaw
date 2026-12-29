//! L2-penalised logistic regression by Newton steps (section 7.2).
//!
//! With `z_i = β_0 + x_i·β` and labels `y_i`, the fit minimises
//! `Σ_i [ln(1 + e^{z_i}) − y_i z_i] + (λ/2)‖β‖²`, the intercept `β_0` free. It
//! starts at zero, takes full Newton steps and stops when the Euclidean norm of
//! the whole gradient, intercept included, is below [`TOLERANCE`].
//!
//! The design is sparse: each row holds a few hashed words among
//! [`BUCKETS`](super::BUCKETS). Each Newton system is therefore solved by
//! conjugate gradients to a relative residual of 1e-10, preconditioned by the
//! exact inverse of the dense block and the diagonal of the word block. The
//! steps are those of a direct solve to that precision, and convergence is
//! judged on the exact gradient. One fit runs on one thread, so it does not
//! depend on the number of threads.

use super::features::{Features, BUCKETS, NUMERIC, PLACE};
use super::Error;

/// Penalty `λ` on the summed loss (section 7.2).
pub const LAMBDA: f64 = 10.0;
/// The gradient norm must fall below this (section 7.2).
pub const TOLERANCE: f64 = 1e-6;
/// Most Newton steps (section 7.2).
pub const MAX_STEPS: usize = 100;

/// Dense columns: the intercept, the numeric and the place features.
const DENSE: usize = 1 + NUMERIC + PLACE;
/// All coefficients: the dense ones, then one per bucket.
const WIDTH: usize = DENSE + BUCKETS;
/// Relative residual of each Newton system.
const SOLVE: f64 = 1e-10;

/// Mean and standard deviation of each numeric feature in the training part.
#[derive(Debug, Clone, Copy, Default)]
struct Scale {
    mean: [f64; NUMERIC],
    /// 0 for a feature that is constant in the training part.
    deviation: [f64; NUMERIC],
}

impl Scale {
    /// Divisor `n`. A constant feature is recognised by its values, not by a
    /// rounded deviation.
    fn of(rows: &[&Features]) -> Self {
        let mut scale = Self::default();
        let n = rows.len() as f64;
        for k in 0..NUMERIC {
            let values = || rows.iter().map(|row| row.numeric[k]);
            let first = values().next().unwrap_or(0.0);
            if values().all(|v| v == first) {
                scale.mean[k] = first;
                continue;
            }
            let mean = values().sum::<f64>() / n;
            let variance = values().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n;
            scale.mean[k] = mean;
            scale.deviation[k] = variance.sqrt();
        }
        scale
    }

    /// The dense row: 1, the standardised numeric features (0 for a constant
    /// one) and the place shares.
    fn dense(&self, row: &Features) -> [f64; DENSE] {
        let mut x = [0.0; DENSE];
        x[0] = 1.0;
        for k in 0..NUMERIC {
            if self.deviation[k] > 0.0 {
                x[1 + k] = (row.numeric[k] - self.mean[k]) / self.deviation[k];
            }
        }
        x[1 + NUMERIC..].copy_from_slice(&row.place);
        x
    }
}

/// A fitted classifier.
#[derive(Debug, Clone)]
pub struct Model {
    scale: Scale,
    beta: Vec<f64>,
    steps: usize,
}

/// The training rows: dense columns and the set words of each.
struct Design<'a> {
    dense: Vec<[f64; DENSE]>,
    words: Vec<&'a [u32]>,
}

impl Design<'_> {
    fn linear(&self, i: usize, v: &[f64]) -> f64 {
        linear(&self.dense[i], self.words[i], v)
    }

    /// Adds `t` times row `i` to `out`.
    fn add(&self, i: usize, t: f64, out: &mut [f64]) {
        for (o, x) in out.iter_mut().zip(&self.dense[i]) {
            *o += t * x;
        }
        for &word in self.words[i] {
            out[DENSE + word as usize] += t;
        }
    }

    fn gradient(&self, labels: &[bool], beta: &[f64], weights: &mut [f64]) -> Vec<f64> {
        let mut gradient = penalty(beta);
        for (i, &label) in labels.iter().enumerate() {
            let p = sigmoid(self.linear(i, beta));
            weights[i] = p * (1.0 - p);
            self.add(i, p - f64::from(u8::from(label)), &mut gradient);
        }
        gradient
    }

    /// `(X'WX + λI₀)·v`, `I₀` the identity without the intercept.
    fn hessian_times(&self, weights: &[f64], v: &[f64]) -> Vec<f64> {
        let mut out = penalty(v);
        for (i, &w) in weights.iter().enumerate() {
            self.add(i, w * self.linear(i, v), &mut out);
        }
        out
    }
}

/// `λ` times `v`, but 0 for the intercept.
fn penalty(v: &[f64]) -> Vec<f64> {
    let mut out: Vec<f64> = v.iter().map(|x| LAMBDA * x).collect();
    out[0] = 0.0;
    out
}

fn linear(dense: &[f64; DENSE], words: &[u32], beta: &[f64]) -> f64 {
    let fixed: f64 = dense.iter().zip(beta).map(|(x, b)| x * b).sum();
    words
        .iter()
        .fold(fixed, |sum, &word| sum + beta[DENSE + word as usize])
}

fn sigmoid(z: f64) -> f64 {
    if z >= 0.0 {
        1.0 / (1.0 + (-z).exp())
    } else {
        let e = z.exp();
        e / (1.0 + e)
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Cholesky factor and word diagonal, the preconditioner of one Newton system.
struct Preconditioner {
    factor: [[f64; DENSE]; DENSE],
    words: Vec<f64>,
}

impl Preconditioner {
    /// `None` if the dense block is not positive definite.
    fn new(design: &Design<'_>, weights: &[f64]) -> Option<Self> {
        let mut block = [[0.0; DENSE]; DENSE];
        let mut words = vec![LAMBDA; BUCKETS];
        for (i, &w) in weights.iter().enumerate() {
            let x = &design.dense[i];
            for r in 0..DENSE {
                for c in 0..=r {
                    block[r][c] += w * x[r] * x[c];
                }
            }
            for &word in design.words[i] {
                words[word as usize] += w;
            }
        }
        for (k, row) in block.iter_mut().enumerate().skip(1) {
            row[k] += LAMBDA;
        }
        // In place: the lower triangle becomes L with L·L' = block.
        for r in 0..DENSE {
            for c in 0..=r {
                let rest = block[r][c] - (0..c).map(|k| block[r][k] * block[c][k]).sum::<f64>();
                if r == c {
                    if rest.is_nan() || rest <= 0.0 {
                        return None;
                    }
                    block[r][r] = rest.sqrt();
                } else {
                    block[r][c] = rest / block[c][c];
                }
            }
        }
        Some(Self {
            factor: block,
            words,
        })
    }

    fn apply(&self, residual: &[f64]) -> Vec<f64> {
        let l = &self.factor;
        let mut out = residual.to_vec();
        for r in 0..DENSE {
            let rest = out[r] - (0..r).map(|k| l[r][k] * out[k]).sum::<f64>();
            out[r] = rest / l[r][r];
        }
        for r in (0..DENSE).rev() {
            let rest = out[r] - (r + 1..DENSE).map(|k| l[k][r] * out[k]).sum::<f64>();
            out[r] = rest / l[r][r];
        }
        for (o, d) in out[DENSE..].iter_mut().zip(&self.words) {
            *o /= d;
        }
        out
    }
}

/// Solves `H·s = gradient` by preconditioned conjugate gradients.
fn solve(design: &Design<'_>, weights: &[f64], gradient: &[f64]) -> Option<Vec<f64>> {
    let preconditioner = Preconditioner::new(design, weights)?;
    let target = SOLVE * dot(gradient, gradient).sqrt();
    let mut step = vec![0.0; WIDTH];
    let mut residual = gradient.to_vec();
    let mut z = preconditioner.apply(&residual);
    let mut direction = z.clone();
    let mut rz = dot(&residual, &z);
    // Exact arithmetic would finish within WIDTH iterations.
    for _ in 0..WIDTH {
        if dot(&residual, &residual).sqrt() <= target {
            break;
        }
        let image = design.hessian_times(weights, &direction);
        let alpha = rz / dot(&direction, &image);
        for k in 0..WIDTH {
            step[k] += alpha * direction[k];
            residual[k] -= alpha * image[k];
        }
        z = preconditioner.apply(&residual);
        let next = dot(&residual, &z);
        let beta = next / rz;
        rz = next;
        for k in 0..WIDTH {
            direction[k] = z[k] + beta * direction[k];
        }
    }
    Some(step)
}

impl Model {
    /// Fit on a training part. The numeric features are standardised on these
    /// rows alone (mean and standard deviation with divisor `n`; a constant
    /// feature becomes 0); place and word features are used as they are.
    ///
    /// # Errors
    /// [`Error::LabelCount`], or [`Error::NotConverged`] if the gradient norm
    /// is not below [`TOLERANCE`] after [`MAX_STEPS`] steps.
    pub fn fit(rows: &[&Features], labels: &[bool]) -> Result<Self, Error> {
        if rows.len() != labels.len() {
            return Err(Error::LabelCount {
                rows: rows.len(),
                labels: labels.len(),
            });
        }
        let scale = Scale::of(rows);
        let design = Design {
            dense: rows.iter().map(|row| scale.dense(row)).collect(),
            words: rows.iter().map(|row| row.words.as_slice()).collect(),
        };
        let mut beta = vec![0.0; WIDTH];
        let mut weights = vec![0.0; rows.len()];
        let mut steps = 0;
        loop {
            let gradient = design.gradient(labels, &beta, &mut weights);
            let gradient_norm = dot(&gradient, &gradient).sqrt();
            if gradient_norm < TOLERANCE {
                return Ok(Self { scale, beta, steps });
            }
            let failed = Error::NotConverged {
                steps,
                gradient_norm,
            };
            if steps == MAX_STEPS || !gradient_norm.is_finite() {
                return Err(failed);
            }
            let step = solve(&design, &weights, &gradient).ok_or(failed)?;
            for (b, s) in beta.iter_mut().zip(step) {
                *b -= s;
            }
            steps += 1;
        }
    }

    /// The predicted chance that an item is linked.
    #[must_use]
    pub fn predict(&self, row: &Features) -> f64 {
        sigmoid(linear(&self.scale.dense(row), &row.words, &self.beta))
    }

    /// Newton steps taken.
    #[must_use]
    pub fn steps(&self) -> usize {
        self.steps
    }

    /// The intercept `β_0`.
    #[must_use]
    pub fn intercept(&self) -> f64 {
        self.beta[0]
    }

    /// The penalised coefficients: [`NUMERIC`] standardised numeric ones,
    /// [`PLACE`] place ones, then one per bucket.
    #[must_use]
    pub fn coefficients(&self) -> &[f64] {
        &self.beta[1..]
    }
}

#[cfg(test)]
mod tests;
