// SPDX-License-Identifier: GPL-3.0-or-later
//! The random numbers of NumPy: the same seed gives the same numbers here, so an old scene scatters its points where it did.

/// NumPy's `default_rng`: PCG64, begun with the numbers that a seed is spread to.
#[derive(Clone)]
pub struct Random {
    state: u128,
    step: u128,
    /// The other half of a number that only 32 bits were taken from.
    left: Option<u32>,
}

const TIMES: u128 = 0x2360_ed05_1fc6_5da4_4385_df64_9fcc_f645;

impl Random {
    pub fn new(seed: &[u64]) -> Random {
        let words = spread(seed);
        let two = |i: usize| u128::from(words[i]) | u128::from(words[i + 1]) << 32;
        let [state, step] = [0, 4].map(|i| two(i) << 64 | two(i + 2));
        let mut made = Random {
            state: 0,
            step: step << 1 | 1,
            left: None,
        };
        made.turn();
        made.state = made.state.wrapping_add(state);
        made.turn();
        made
    }

    fn turn(&mut self) {
        self.state = self.state.wrapping_mul(TIMES).wrapping_add(self.step);
    }

    /// As if so many numbers with decimals had been drawn, at once.
    pub fn skip(&mut self, mut many: u64) {
        let (mut times, mut step) = (TIMES, self.step);
        while many > 0 {
            if many & 1 == 1 {
                self.state = self.state.wrapping_mul(times).wrapping_add(step);
            }
            step = step.wrapping_mul(times.wrapping_add(1));
            times = times.wrapping_mul(times);
            many >>= 1;
        }
    }

    fn bits(&mut self) -> u64 {
        self.turn();
        let mixed = (self.state >> 64) as u64 ^ self.state as u64;
        mixed.rotate_right((self.state >> 122) as u32)
    }

    /// From 0 up to 1, without 1.
    pub fn number(&mut self) -> f64 {
        (self.bits() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    pub fn numbers<const N: usize>(&mut self) -> [f64; N] {
        std::array::from_fn(|_| self.number())
    }

    /// A whole number from 0 up to `end`, without `end`.
    pub fn whole(&mut self, end: u32) -> u32 {
        if end <= 1 {
            return 0;
        }
        loop {
            let half = self.left.take().unwrap_or_else(|| {
                let bits = self.bits();
                self.left = Some((bits >> 32) as u32);
                bits as u32
            });
            let made = u64::from(half) * u64::from(end);
            // a few numbers would come once too often: those are drawn again
            if made as u32 >= end || made as u32 >= end.wrapping_neg() % end {
                return (made >> 32) as u32;
            }
        }
    }
}

/// NumPy's `SeedSequence`: 8 numbers in which every bit of the seed counts.
fn spread(seed: &[u64]) -> [u32; 8] {
    let words: Vec<u32> = seed
        .iter()
        .flat_map(|s| match (*s as u32, (s >> 32) as u32) {
            (low, 0) => vec![low],
            (low, high) => vec![low, high],
        })
        .collect();
    let stir = |x: u32, by: &mut u32, times: u32| {
        let x = x ^ *by;
        *by = by.wrapping_mul(times);
        let x = x.wrapping_mul(*by);
        x ^ x >> 16
    };
    let mix = |a: u32, b: u32| {
        let x = a.wrapping_mul(0xca01_f9dd).wrapping_sub(b.wrapping_mul(0x4973_f715));
        x ^ x >> 16
    };
    let mut by = 0x43b0_d7e5;
    let mut first = |x| stir(x, &mut by, 0x931e_8875);
    let mut pool: [u32; 4] = std::array::from_fn(|i| first(words.get(i).copied().unwrap_or(0)));
    for from in 0..4 {
        for to in (0..4).filter(|to| *to != from) {
            pool[to] = mix(pool[to], first(pool[from]));
        }
    }
    for word in words.iter().skip(4) {
        pool.iter_mut().for_each(|p| *p = mix(*p, first(*word)));
    }
    let mut by = 0x8b51_f9dd;
    std::array::from_fn(|i| stir(pool[i % 4], &mut by, 0x58f3_8ded))
}

#[cfg(test)]
mod tests {
    use orrastra_scene::Value;

    use super::*;

    #[test]
    fn numbers_are_numpys() {
        let file = include_str!("../../../tests/old-app/answers/tables/random.jsonl");
        let mut checked = 0;
        for line in file.lines() {
            let Value::Map(line) = Value::read(line).unwrap() else {
                panic!("no line")
            };
            let seed: Option<Vec<f64>> = match line.get("seed").unwrap() {
                Value::List(all) => all.iter().map(Value::number).collect(),
                one => one.number().map(|n| vec![n]),
            };
            let Some(seed) = seed.filter(|all| all.iter().all(|n| *n >= 0.0)) else {
                continue;
            };
            let mut random = Random::new(&seed.iter().map(|n| *n as u64).collect::<Vec<_>>());
            let want = line.get("result").and_then(Value::list).unwrap();
            let made: Vec<f64> = match line.text("draw").map(|d| &**d) {
                Some("random") => want.iter().map(|_| random.number()).collect(),
                Some("whole numbers 0 to 9") => want.iter().map(|_| f64::from(random.whole(10))).collect(),
                Some("random, whole, random") => {
                    let mut all = random.numbers::<2>().to_vec();
                    all.extend((0..3).map(|_| f64::from(random.whole(10))));
                    all.extend(random.numbers::<2>());
                    all
                }
                _ => continue,
            };
            for (made, want) in made.iter().zip(want) {
                let want = want.number().unwrap();
                assert!((made - want).abs() < 1e-12, "{seed:?}: {made}, not {want}");
            }
            checked += 1;
        }
        assert!(checked >= 20, "{checked}");
        let (mut one, mut other) = (Random::new(&[7]), Random::new(&[7]));
        (0..1000).for_each(|_| _ = one.number());
        other.skip(1000);
        assert_eq!(one.number(), other.number());
    }
}
