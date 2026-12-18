//! Deterministic SplitMix64 selection used by LT fountain frames.

const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const MIX1: u64 = 0xBF58_476D_1CE4_E5B9;
const MIX2: u64 = 0x94D0_49BB_1331_11EB;

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(state: u64) -> Self {
        Self { state }
    }

    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GAMMA);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(MIX1);
        z = (z ^ (z >> 27)).wrapping_mul(MIX2);
        z ^ (z >> 31)
    }
}

/// Source block indices XORed into the odd-`seq` frame at `seq`.
///
/// Every returned index is unique and in `0..k`. `k` must be non-zero.
pub(crate) fn chosen_indices(session_id: u32, seq: u32, k: u16) -> Vec<u16> {
    debug_assert!(k >= 1);
    let k64 = u64::from(k);
    let state = (u64::from(session_id) << 32) | u64::from(seq);
    let mut rng = SplitMix64::new(state);

    let x = 1 + (rng.next() % k64);
    let degree = k64.div_ceil(x);

    let mut chosen = Vec::with_capacity(degree as usize);
    let mut seen = vec![false; k as usize];
    while (chosen.len() as u64) < degree {
        let idx = (rng.next() % k64) as u16;
        if !seen[idx as usize] {
            seen[idx as usize] = true;
            chosen.push(idx);
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix_known_values() {
        // Canonical SplitMix64 sequence for seed 0.
        let mut rng = SplitMix64::new(0);
        assert_eq!(rng.next(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(rng.next(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(rng.next(), 0x06C4_5D18_8009_454F);
    }

    #[test]
    fn chosen_indices_are_unique_and_in_range() {
        for k in [1u16, 2, 3, 7, 100, 1000] {
            for seq in (1u32..=201).step_by(2) {
                let chosen = chosen_indices(0x1234_5678, seq, k);
                assert!(!chosen.is_empty());
                assert!(chosen.len() <= k as usize);
                let mut sorted = chosen.clone();
                sorted.sort_unstable();
                sorted.dedup();
                assert_eq!(sorted.len(), chosen.len());
                assert!(chosen.iter().all(|&i| i < k));
            }
        }
    }

    #[test]
    fn degree_is_ceil_k_over_x() {
        // k = 1 always one block.
        assert_eq!(chosen_indices(1, 1, 1), vec![0]);
        // Verify the documented arithmetic against a manual re-implementation.
        for (session, seq, k) in [
            (0x1234_5678u32, 1u32, 100u16),
            (7, 99, 13),
            (u32::MAX, u32::MAX, 255),
        ] {
            let k64 = u64::from(k);
            let mut rng = SplitMix64::new((u64::from(session) << 32) | u64::from(seq));
            let x = 1 + (rng.next() % k64);
            let degree = k64.div_ceil(x);
            let chosen = chosen_indices(session, seq, k);
            assert_eq!(chosen.len() as u64, degree);
        }
    }
}
