//! The noise a latent patch starts from.
//!
//! The flow head turns one block of Gaussian noise into one latent patch, so the noise is the only random input
//! a render has. It is drawn here, by a small generator this crate defines, so that a seed gives the same render
//! on every platform and a single patch can be drawn again without the patches before it.
//!
//! # The documented order
//!
//! Patch `i` of a render with seed `s` gets `feat_dim * patch_size` standard normal values, **channel by
//! channel**: the value for channel `c` and frame `f` is at `c * patch_size + f`. They come from:
//!
//! 1. a SplitMix64 generator started at `s + i * 0xD1B54A32D192ED03` (wrapping), whose first four outputs seed
//! 2. a xoshiro256++ generator; each of its outputs `x` gives a uniform `u = (x >> 11) * 2^-53` in `[0, 1)`;
//! 3. uniforms are taken in pairs `(a, b)` and turned into two normals by Box-Muller, in 64-bit arithmetic:
//!    `r = sqrt(-2 ln(1 - a))`, then `r cos(2 pi b)` and `r sin(2 pi b)`, in that order. An odd count drops the
//!    last sine.
//!
//! The values are rounded to 32 bits, and the engine multiplies them by the temperature.
//! `tools/dump_reference.py` holds the same generator in Python, which is how the reference is run on the engine's
//! noise for the parity check.

/// Where a patch's starting noise comes from.
pub trait Noise {
    /// Fill `out` (`feat_dim * patch_size` values, channel by channel) with the unit normal noise of patch `patch`.
    fn fill(&mut self, patch: usize, out: &mut [f32]);
}

/// The engine's own noise: a function of the seed and the patch index alone.
#[derive(Debug, Clone, Copy)]
pub struct Seeded(pub u64);

/// What a patch index moves the seed by.
pub const PATCH_STRIDE: u64 = 0xD1B5_4A32_D192_ED03;

fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

struct Xoshiro([u64; 4]);

impl Xoshiro {
    fn new(mut seed: u64) -> Self {
        Xoshiro([
            splitmix(&mut seed),
            splitmix(&mut seed),
            splitmix(&mut seed),
            splitmix(&mut seed),
        ])
    }

    fn next(&mut self) -> u64 {
        let s = &mut self.0;
        let out = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        out
    }

    fn uniform(&mut self) -> f64 {
        (self.next() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }
}

impl Noise for Seeded {
    fn fill(&mut self, patch: usize, out: &mut [f32]) {
        let mut rng = Xoshiro::new(self.0.wrapping_add((patch as u64).wrapping_mul(PATCH_STRIDE)));
        for pair in out.chunks_mut(2) {
            let (a, b) = (rng.uniform(), rng.uniform());
            let r = (-2.0 * (1.0 - a).ln()).sqrt();
            let angle = 2.0 * std::f64::consts::PI * b;
            pair[0] = (r * angle.cos()) as f32;
            if let Some(second) = pair.get_mut(1) {
                *second = (r * angle.sin()) as f32;
            }
        }
    }
}

/// Noise handed in from outside, one block a patch: what a parity check uses to give the engine the reference's
/// own draws. A patch past the last block gets zeros, which no check should reach.
#[derive(Debug, Clone, Default)]
pub struct Injected(pub Vec<Vec<f32>>);

impl Noise for Injected {
    fn fill(&mut self, patch: usize, out: &mut [f32]) {
        match self.0.get(patch) {
            Some(block) if block.len() == out.len() => out.copy_from_slice(block),
            _ => out.fill(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_depends_on_the_seed_and_its_index_alone() {
        let mut a = vec![0f32; 256];
        let mut b = vec![0f32; 256];
        Seeded(7).fill(3, &mut a);
        // Drawing other patches first changes nothing.
        let mut other = Seeded(7);
        other.fill(0, &mut b);
        other.fill(3, &mut b);
        assert_eq!(a, b);
        Seeded(7).fill(4, &mut b);
        assert_ne!(a, b, "another patch is other noise");
        Seeded(8).fill(3, &mut b);
        assert_ne!(a, b, "another seed is other noise");
    }

    #[test]
    fn the_first_values_are_the_documented_ones() {
        // Pinned, so a change to the generator is a change someone made on purpose: the reference dump tool holds
        // the same generator and prints the same four values (`dump_reference.py --noise-check`).
        let mut v = [0f32; 4];
        Seeded(20261218).fill(0, &mut v);
        let pinned = include_str!("../fixtures/noise-seed-20261218-patch-0.txt");
        let want: Vec<f32> = pinned.split_whitespace().map(|x| x.parse().unwrap()).collect();
        assert_eq!(v.to_vec(), want);
    }

    #[test]
    fn it_is_unit_normal() {
        let mut v = vec![0f32; 1 << 16];
        Seeded(1).fill(0, &mut v);
        let n = v.len() as f64;
        let mean = v.iter().map(|x| *x as f64).sum::<f64>() / n;
        let var = v.iter().map(|x| (*x as f64 - mean).powi(2)).sum::<f64>() / n;
        assert!(mean.abs() < 0.02, "mean {mean}");
        assert!((var - 1.0).abs() < 0.03, "variance {var}");
        assert!(v.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn an_odd_count_drops_the_last_sine() {
        let mut odd = [0f32; 5];
        let mut even = [0f32; 6];
        Seeded(2).fill(1, &mut odd);
        Seeded(2).fill(1, &mut even);
        assert_eq!(odd[..], even[..5]);
    }

    #[test]
    fn injected_noise_is_handed_back_and_missing_blocks_are_zero() {
        let mut n = Injected(vec![vec![1.0, 2.0]]);
        let mut out = [9f32; 2];
        n.fill(0, &mut out);
        assert_eq!(out, [1.0, 2.0]);
        n.fill(1, &mut out);
        assert_eq!(out, [0.0, 0.0]);
    }
}
