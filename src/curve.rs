//! The path of text lines in photos: level, tilted, or bent like an open book page.

/// Height of a line at every column. Level text is exactly zero everywhere.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Curve {
    origin: f64,
    /// Factors of the first, second and third power of the distance from `origin`.
    powers: [f64; 3],
}

impl Curve {
    #[cfg(test)]
    pub(crate) fn new(origin: f64, powers: [f64; 3]) -> Self {
        Self { origin, powers }
    }
    pub(crate) fn tilted(slope: f64) -> Self {
        Self {
            origin: 0.0,
            powers: [slope, 0.0, 0.0],
        }
    }
    pub(crate) fn is_level(&self) -> bool {
        self.powers == [0.0; 3]
    }
    /// The slope when the lines are straight.
    pub(crate) fn slope(&self) -> Option<f64> {
        (self.powers[1] == 0.0 && self.powers[2] == 0.0).then_some(self.powers[0])
    }
    fn at(&self, x: f64) -> f64 {
        let t = x - self.origin;
        t * (self.powers[0] + t * (self.powers[1] + t * self.powers[2]))
    }
    /// How much lower the line is at `to` than at `from`.
    pub(crate) fn rise(&self, from: f64, to: f64) -> f64 {
        if self.is_level() {
            0.0
        } else {
            self.at(to) - self.at(from)
        }
    }
    /// The same curve in an image stretched by `x` and `y`.
    pub(crate) fn scaled(&self, x: f64, y: f64) -> Self {
        Self {
            origin: self.origin * x,
            powers: [
                self.powers[0] * y / x,
                self.powers[1] * y / (x * x),
                self.powers[2] * y / (x * x * x),
            ],
        }
    }

    /// The shape shared by `lines`, whatever their heights are, and what is left of each line.
    pub(crate) fn fit(lines: &[&[(f64, f64)]], degree: usize) -> (Self, Vec<f64>) {
        let ends = lines.iter().flat_map(|l| l.iter()).map(|p| p.0);
        let (low, high) = ends.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
        if lines.is_empty() || high <= low {
            return (Self::default(), vec![0.0; lines.len()]);
        }
        let origin = (low + high) / 2.0;
        let scale = (high - low) / 2.0;
        // Powers of the column and the height, each relative to its mean in the line.
        let relative = |line: &[(f64, f64)]| -> Vec<[f64; 4]> {
            let mut rows: Vec<_> = line
                .iter()
                .map(|&(x, y)| {
                    let t = (x - origin) / scale;
                    [t, t * t, t * t * t, y]
                })
                .collect();
            for i in 0..4 {
                let mean = rows.iter().map(|r| r[i]).sum::<f64>() / rows.len().max(1) as f64;
                rows.iter_mut().for_each(|r| r[i] -= mean);
            }
            rows
        };
        let rows: Vec<_> = lines.iter().map(|line| relative(line)).collect();
        let mut matrix = [[0.0; 4]; 3];
        for row in rows.iter().flatten() {
            for i in 0..degree {
                for j in 0..degree {
                    matrix[i][j] += row[i] * row[j];
                }
                matrix[i][3] += row[i] * row[3];
            }
        }
        let factors = solve(matrix, degree);
        let left = rows
            .iter()
            .map(|line| {
                let sum: f64 = line
                    .iter()
                    .map(|r| {
                        let guess: f64 = (0..degree).map(|i| factors[i] * r[i]).sum();
                        (r[3] - guess).powi(2)
                    })
                    .sum();
                (sum / line.len().max(1) as f64).sqrt()
            })
            .collect();
        let powers = [
            factors[0] / scale,
            factors[1] / (scale * scale),
            factors[2] / (scale * scale * scale),
        ];
        (Self { origin, powers }, left)
    }

    /// This curve followed by the straight or bent correction `other`.
    pub(crate) fn plus(&self, other: &Self) -> Self {
        // Expand `other` around the origin of this curve.
        let d = self.origin - other.origin;
        let [a, b, c] = other.powers;
        Self {
            origin: self.origin,
            powers: [
                self.powers[0] + a + 2.0 * b * d + 3.0 * c * d * d,
                self.powers[1] + b + 3.0 * c * d,
                self.powers[2] + c,
            ],
        }
    }
}

fn solve(mut m: [[f64; 4]; 3], n: usize) -> [f64; 3] {
    let mut output = [0.0; 3];
    for i in 0..n {
        let pivot = (i..n)
            .max_by(|&a, &b| m[a][i].abs().total_cmp(&m[b][i].abs()))
            .unwrap_or(i);
        m.swap(i, pivot);
        if m[i][i].abs() < 1e-9 {
            return output;
        }
        let row = m[i];
        for other in m.iter_mut().take(n).skip(i + 1) {
            let factor = other[i] / row[i];
            for (value, own) in other.iter_mut().zip(row) {
                *value -= factor * own;
            }
        }
    }
    for i in (0..n).rev() {
        let known: f64 = (i + 1..n).map(|j| m[i][j] * output[j]).sum();
        output[i] = (m[i][3] - known) / m[i][i];
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_different_heights_and_lengths_share_one_shape() {
        let page = Curve::new(300.0, [0.02, -4e-4, 3e-7]);
        let line = |from: i32, to: i32, y: f64| -> Vec<(f64, f64)> {
            (from..to)
                .map(|x| (f64::from(x), y + page.at(f64::from(x))))
                .collect()
        };
        let lines = [line(0, 600, 40.0), line(20, 580, 70.0), line(0, 260, 100.0)];
        let views: Vec<_> = lines.iter().map(Vec::as_slice).collect();
        let (fitted, left) = Curve::fit(&views, 3);
        assert!(left.iter().all(|&rest| rest < 1e-6));
        for (a, b) in [(0.0, 600.0), (50.0, 300.0)] {
            assert!((fitted.rise(a, b) - page.rise(a, b)).abs() < 1e-6);
        }
        let stretched = fitted.scaled(2.0, 3.0);
        assert!((stretched.rise(0.0, 1200.0) - 3.0 * page.rise(0.0, 600.0)).abs() < 1e-6);
        let sum = page.plus(&Curve::new(100.0, [0.1, 2e-4, 0.0]));
        let extra = Curve::new(100.0, [0.1, 2e-4, 0.0]);
        let expected = page.rise(10.0, 500.0) + extra.rise(10.0, 500.0);
        assert!((sum.rise(10.0, 500.0) - expected).abs() < 1e-9);
        assert_eq!(page.slope(), None);
        assert!(Curve::tilted(0.0).is_level());
    }
}
