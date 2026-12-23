//! The only source of variety: a counter-based generator, so a run is the same on every machine.

/// SplitMix64 (Steele, Lea and Flood, "Fast Splittable Pseudorandom Number Generators", 2014).
#[derive(Debug, Clone)]
pub(crate) struct Rng(u64);

impl Rng {
    /// A stream for one thing: the family's name and the thing's number give its own stream, so
    /// adding documents to one family never changes another.
    pub(crate) fn of(family: &str, number: usize) -> Self {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        for byte in family.bytes() {
            seed = (seed ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3);
        }
        let number = u64::try_from(number).unwrap_or(u64::MAX);
        let mut rng = Self(seed ^ number.wrapping_mul(0xD6E8_FEB8_6659_FD93));
        let _ = rng.next();
        rng
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `n`; zero when `n` is zero.
    pub(crate) fn below(&mut self, n: usize) -> usize {
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        if n == 0 {
            return 0;
        }
        usize::try_from(self.next() % n).unwrap_or(0)
    }

    /// A whole number from `low` to `high`, both included.
    pub(crate) fn between(&mut self, low: i64, high: i64) -> i64 {
        let span = usize::try_from(high.saturating_sub(low).saturating_add(1)).unwrap_or(1);
        low.saturating_add(i64::try_from(self.below(span)).unwrap_or(0))
    }

    /// True `per_thousand` times in a thousand.
    pub(crate) fn chance(&mut self, per_thousand: usize) -> bool {
        self.below(1000) < per_thousand
    }

    /// A number in `[0, 1)`.
    pub(crate) fn unit(&mut self) -> f64 {
        let high = u32::try_from(self.next() >> 32).unwrap_or(0);
        f64::from(high) / 4_294_967_296.0
    }

    /// A number below `n` that is small far more often than large: the cube of a uniform draw.
    /// A few customers place most of the orders.
    pub(crate) fn skewed(&mut self, n: usize) -> usize {
        let draw = u128::from(self.next() >> 44);
        let cubed = draw * draw * draw;
        let n = u128::try_from(n).unwrap_or(0);
        usize::try_from((cubed * n) >> 60).unwrap_or(0)
    }

    /// One of `items`; the empty string when there are none.
    pub(crate) fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        let at = self.below(items.len());
        items.get(at).copied().unwrap_or_default()
    }

    /// One of `items`, the earlier ones far more often.
    pub(crate) fn pick_skewed<'a>(&mut self, items: &[&'a str]) -> &'a str {
        let at = self.skewed(items.len());
        items.get(at).copied().unwrap_or_default()
    }
}
