use rand::Rng;

use super::*;
use crate::seeds::Seeds;

fn row(numeric: [f64; NUMERIC], words: &[u32]) -> Features {
    Features {
        numeric,
        place: [0.0; PLACE],
        words: words.to_vec(),
    }
}

fn fit(rows: &[Features], labels: &[bool]) -> Model {
    let rows: Vec<&Features> = rows.iter().collect();
    Model::fit(&rows, labels).unwrap()
}

#[test]
fn intercept_alone_has_a_closed_form() {
    // Nothing varies: the fit is ln(k/(n − k)) with every coefficient 0, the
    // intercept being unpenalised.
    let rows = vec![row([0.3, 1.0, 2.0, 0.0], &[]); 10];
    let labels: Vec<bool> = (0..10).map(|i| i < 7).collect();
    let model = fit(&rows, &labels);
    assert!((model.intercept() - (7.0f64 / 3.0).ln()).abs() < 1e-7);
    assert!(model.coefficients().iter().all(|&b| b == 0.0));
    assert!((model.predict(&rows[0]) - 0.7).abs() < 1e-7);
}

/// The root of an increasing function.
fn root(f: impl Fn(f64) -> f64) -> f64 {
    let (mut low, mut high) = (-60.0, 60.0);
    for _ in 0..200 {
        let middle = 0.5 * (low + high);
        if f(middle) > 0.0 {
            high = middle;
        } else {
            low = middle;
        }
    }
    low
}

#[test]
fn one_word_matches_an_independent_solution() {
    // 30 rows without the word, 8 linked; 20 with it, 17 linked. Stationarity:
    //   30σ(a) − 8 + 20σ(a + b) − 17 = 0,  20σ(a + b) − 17 + 10b = 0.
    // For each a the second gives b; the first is then solved for a.
    let mut rows = vec![row([0.0; 4], &[]); 30];
    rows.extend(vec![row([0.0; 4], &[99]); 20]);
    let labels: Vec<bool> = (0..50).map(|i| i < 8 || (30..47).contains(&i)).collect();
    let b_of = |a: f64| root(|b| 20.0 * sigmoid(a + b) - 17.0 + LAMBDA * b);
    let a = root(|a| 30.0 * sigmoid(a) - 8.0 + 20.0 * sigmoid(a + b_of(a)) - 17.0);
    let model = fit(&rows, &labels);
    assert!((model.intercept() - a).abs() < 1e-6);
    let found = model.coefficients()[NUMERIC + PLACE + 99];
    assert!((found - b_of(a)).abs() < 1e-6, "{found} is not {}", b_of(a));
}

#[test]
fn separable_data_converges_because_of_the_penalty() {
    let mut rows = vec![row([0.0; 4], &[1]); 500];
    rows.extend(vec![row([1.0, 1.0, 1.0, 0.0], &[2]); 500]);
    let labels: Vec<bool> = (0..1000).map(|i| i >= 500).collect();
    let model = fit(&rows, &labels);
    assert!(model.steps() < 30);
    assert!(model.predict(&rows[0]) < 0.1 && model.predict(&rows[999]) > 0.9);
    assert!(model.coefficients().iter().all(|b| b.abs() < 10.0));
}

#[test]
fn one_class_and_no_rows_are_finite() {
    let rows = vec![row([0.0; 4], &[3]); 20];
    let model = fit(&rows, &[true; 20]);
    assert!(model.predict(&rows[0]) > 0.999);
    assert_eq!(fit(&[], &[]).steps(), 0);
    assert!(matches!(
        Model::fit(&[&rows[0]], &[]),
        Err(Error::LabelCount { rows: 1, labels: 0 })
    ));
}

#[test]
fn numeric_features_are_standardised_on_the_training_rows() {
    let rows = [
        row([1.0, 5.0, 0.0, 0.0], &[]),
        row([3.0, 5.0, 0.0, 0.0], &[]),
    ];
    let scale = Scale::of(&[&rows[0], &rows[1]]);
    assert_eq!(scale.mean, [2.0, 5.0, 0.0, 0.0]);
    assert_eq!(scale.deviation, [1.0, 0.0, 0.0, 0.0]);
    // A new row: (7 − 2)/1; the constant feature stays 0 whatever its value.
    let x = scale.dense(&row([7.0, 9.0, 4.0, 0.0], &[]));
    assert_eq!(x[..5], [1.0, 5.0, 0.0, 0.0, 0.0]);
}

/// Newton with a full dense Hessian and Gaussian elimination, sharing no code
/// with the fit beyond the standardised design.
fn dense_newton(x: &[Vec<f64>], labels: &[bool]) -> Vec<f64> {
    let width = x[0].len();
    let mut beta = vec![0.0; width];
    for _ in 0..50 {
        let mut system = vec![vec![0.0; width + 1]; width];
        for k in 1..width {
            system[k][k] = LAMBDA;
            system[k][width] = LAMBDA * beta[k];
        }
        for (row, &y) in x.iter().zip(labels) {
            let z: f64 = row.iter().zip(&beta).map(|(a, b)| a * b).sum();
            let p = 1.0 / (1.0 + (-z).exp());
            for r in (0..width).filter(|&r| row[r] != 0.0) {
                for c in 0..width {
                    system[r][c] += p * (1.0 - p) * row[r] * row[c];
                }
                system[r][width] += (p - f64::from(u8::from(y))) * row[r];
            }
        }
        for k in 0..width {
            let (above, below) = system.split_at_mut(k + 1);
            let pivot = &above[k];
            for row in below {
                let factor = row[k] / pivot[k];
                if factor != 0.0 {
                    for (x, p) in row.iter_mut().zip(pivot).skip(k) {
                        *x -= factor * p;
                    }
                }
            }
        }
        let mut step = vec![0.0; width];
        for k in (0..width).rev() {
            let done: f64 = (k + 1..width).map(|c| system[k][c] * step[c]).sum();
            step[k] = (system[k][width] - done) / system[k][k];
        }
        for (b, s) in beta.iter_mut().zip(&step) {
            *b -= s;
        }
    }
    beta
}

#[test]
fn sparse_solve_matches_a_dense_newton() {
    const WORDS: u32 = 30;
    let mut rng = Seeds::default().generator("test/gapclf/dense");
    let rows: Vec<Features> = (0..400)
        .map(|_| {
            let mut numeric = [0.0; NUMERIC];
            for v in &mut numeric {
                *v = f64::from(rng.gen_range(0..6u32));
            }
            let mut place = [0.0; PLACE];
            place[rng.gen_range(0..PLACE as u32) as usize] = 1.0;
            let words = (0..WORDS).filter(|_| rng.gen_range(0..4u32) == 0).collect();
            Features {
                numeric,
                place,
                words,
            }
        })
        .collect();
    let labels: Vec<bool> = rows
        .iter()
        .map(|r| r.numeric[0] + f64::from(rng.gen_range(0..4u32)) > 4.0)
        .collect();
    let scale = Scale::of(&rows.iter().collect::<Vec<_>>());
    let dense: Vec<Vec<f64>> = rows
        .iter()
        .map(|r| {
            let mut x = scale.dense(r).to_vec();
            x.extend((0..WORDS).map(|w| f64::from(u8::from(r.words.contains(&w)))));
            x
        })
        .collect();
    let expected = dense_newton(&dense, &labels);
    let model = fit(&rows, &labels);
    assert!((model.intercept() - expected[0]).abs() < 1e-7);
    for (k, (found, expected)) in model.coefficients().iter().zip(&expected[1..]).enumerate() {
        assert!((found - expected).abs() < 1e-7, "{k}: {found} {expected}");
    }
}
