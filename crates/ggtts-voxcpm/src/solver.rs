//! The flow solver's arithmetic: the time schedule, the time embedding and the guided Euler step.
//!
//! VoxCPM's flow head is a velocity estimator; a patch is made by integrating it from noise (time 1) to a latent
//! (time 0) with a fixed number of Euler steps. Everything here is plain arithmetic on small arrays, kept apart
//! from the graph code so it can be tested without a model.
//!
//! The schedule and the guidance rule are the reference implementation's (`voxcpm` 2.0.3,
//! `modules/locdit/unified_cfm.py`), re-stated here in 32-bit arithmetic in the same order of operations.

/// The times an `steps`-step solve visits, first to last: `steps + 1` values from 1 down to 0, bent toward the
/// noisy end ("sway sampling" with coefficient 1).
pub fn schedule(steps: usize) -> Vec<f32> {
    let n = steps + 1;
    let step = if n > 1 { -1.0f32 / (n - 1) as f32 } else { 0.0 };
    (0..n)
        .map(|i| {
            // An evenly spaced value the way the reference's library builds it: from the start in the first half,
            // from the end in the second.
            let t = if i < n / 2 {
                1.0 + i as f32 * step
            } else {
                -((n - 1 - i) as f32) * step
            };
            t + ((std::f32::consts::FRAC_PI_2 * t).cos() - 1.0 + t)
        })
        .collect()
}

/// How many of the first steps leave the noise as it is (the estimator is not asked): one in 25 of the schedule's
/// points, and at least one.
pub fn idle_steps(steps: usize) -> usize {
    (((steps + 1) as f64 * 0.04) as usize).max(1)
}

/// The sinusoidal embedding of a time, `dim` wide: sines in the first half, cosines in the second.
pub fn time_embedding(t: f32, dim: usize) -> Vec<f32> {
    let half = dim / 2;
    let rate = -((10000f64).ln() / (half.max(2) - 1) as f64) as f32;
    let mut out = vec![0f32; dim];
    for i in 0..half {
        let angle = 1000.0 * t * (i as f32 * rate).exp();
        out[i] = angle.sin();
        out[half + i] = angle.cos();
    }
    out
}

/// The guided velocity from the estimator's two answers: `with` the conditioning and `without` it.
///
/// The unconditioned answer is first rescaled onto the conditioned one (its projection), then the difference is
/// amplified by `guidance`. At guidance 1 this is `with`.
pub fn guided(with: &[f32], without: &[f32], guidance: f32, out: &mut [f32]) {
    let dot: f32 = with.iter().zip(without).map(|(a, b)| a * b).sum();
    let norm: f32 = without.iter().map(|b| b * b).sum::<f32>() + 1e-8;
    let scale = dot / norm;
    for ((o, a), b) in out.iter_mut().zip(with).zip(without) {
        let base = b * scale;
        *o = base + guidance * (a - base);
    }
}

/// One solve's bookkeeping: which time each step asks the estimator at, and how far it moves.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The time the estimator is asked at, or `None` for an idle step.
    pub ask: Option<f32>,
    /// What the velocity is multiplied by and subtracted.
    pub dt: f32,
}

/// The steps of an `steps`-step solve, in order.
pub fn steps(steps: usize) -> Vec<Step> {
    let span = schedule(steps);
    let idle = idle_steps(steps);
    let mut out = Vec::with_capacity(steps);
    if steps == 0 {
        return out;
    }
    let mut t = span[0];
    let mut dt = span[0] - span[1];
    for step in 1..=steps {
        out.push(Step {
            ask: (step > idle).then_some(t),
            dt,
        });
        t -= dt;
        if step < steps {
            dt = t - span[step + 1];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schedule_runs_from_one_to_zero_and_leans_toward_noise() {
        let s = schedule(10);
        assert_eq!(s.len(), 11);
        assert!((s[0] - 1.0).abs() < 1e-6 && s[10].abs() < 1e-6, "{s:?}");
        assert!(s.windows(2).all(|w| w[0] > w[1]), "it only goes down: {s:?}");
        // Bent: the first step is shorter than an even tenth, the last longer.
        assert!(s[0] - s[1] < 0.1 && s[9] - s[10] > 0.1, "{s:?}");
        // The midpoint, worked by hand: 0.5 + cos(pi/4) - 1 + 0.5.
        assert!((s[5] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6, "{}", s[5]);
    }

    #[test]
    fn the_first_step_is_idle_and_the_rest_ask() {
        let s = steps(10);
        assert_eq!(s.len(), 10);
        assert_eq!(s[0].ask, None);
        assert!(s[1..].iter().all(|x| x.ask.is_some()));
        // The moves add up to the whole way from 1 to 0.
        let total: f32 = s.iter().map(|x| x.dt).sum();
        assert!((total - 1.0).abs() < 1e-5, "{total}");
        // An idle step still moves time on: the second step asks at the schedule's second point.
        assert!((s[1].ask.unwrap() - schedule(10)[1]).abs() < 1e-6);
        assert_eq!(idle_steps(10), 1);
        assert_eq!(idle_steps(60), 2);
        assert!(steps(0).is_empty());
        assert_eq!(steps(1), vec![Step { ask: None, dt: 1.0 }]);
    }

    #[test]
    fn guidance_one_is_the_conditioned_answer_and_more_moves_away_from_the_other() {
        let with = [1.0f32, 2.0, -1.0];
        let without = [0.5f32, 1.0, 0.0];
        let mut out = [0f32; 3];
        guided(&with, &without, 1.0, &mut out);
        for (o, w) in out.iter().zip(with) {
            assert!((o - w).abs() < 1e-6);
        }
        guided(&with, &without, 2.0, &mut out);
        // scale = (0.5 + 2) / 1.25 = 2, base = [1, 2, 0], out = base + 2 * (with - base).
        assert_eq!(out, [1.0, 2.0, -2.0]);
        // A zero unconditioned answer does not divide by zero.
        guided(&with, &[0.0; 3], 2.0, &mut out);
        assert_eq!(out, [2.0, 4.0, -2.0]);
    }

    #[test]
    fn the_time_embedding_is_sines_then_cosines() {
        let e = time_embedding(0.0, 8);
        assert_eq!(e, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        let e = time_embedding(0.001, 8);
        // The first frequency is 1: sin(1000 * 0.001).
        assert!((e[0] - 1f32.sin()).abs() < 1e-6 && (e[4] - 1f32.cos()).abs() < 1e-6);
        // The last frequency is 1/10000.
        assert!((e[3] - 1e-4f32.sin()).abs() < 1e-9);
    }
}
