//! One layer as a bitmap: a bit per printer pixel, rows of 64-bit words.

/// Pixels `start..end` of one row, all set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub row: u32,
    pub start: u32,
    pub end: u32,
}

impl Run {
    pub fn len(&self) -> usize {
        (self.end - self.start) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.end == self.start
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerMask {
    width: usize,
    height: usize,
    words: usize,
    bits: Vec<u64>,
}

impl LayerMask {
    pub fn new(width: usize, height: usize) -> LayerMask {
        let words = width.div_ceil(64);
        LayerMask { width, height, words, bits: vec![0; words * height] }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn get(&self, x: usize, y: usize) -> bool {
        x < self.width && y < self.height && self.bits[y * self.words + x / 64] >> (x % 64) & 1 == 1
    }

    pub fn set(&mut self, x: usize, y: usize, value: bool) {
        assert!(x < self.width && y < self.height, "pixel ({x}, {y}) outside {}×{}", self.width, self.height);
        let word = &mut self.bits[y * self.words + x / 64];
        if value {
            *word |= 1 << (x % 64);
        } else {
            *word &= !(1 << (x % 64));
        }
    }

    /// Sets pixels `start..end` of row `y`, clipped to the row.
    pub fn set_range(&mut self, y: usize, start: usize, end: usize) {
        let end = end.min(self.width);
        if start >= end {
            return;
        }
        let row = &mut self.bits[y * self.words..(y + 1) * self.words];
        let (first, last) = (start / 64, (end - 1) / 64);
        for (w, word) in row.iter_mut().enumerate().take(last + 1).skip(first) {
            let lo = if w == first { start % 64 } else { 0 };
            let hi = if w == last { (end - 1) % 64 + 1 } else { 64 };
            *word |= ones(lo, hi);
        }
    }

    /// Set pixels among `start..end` of row `y`.
    pub fn count_range(&self, y: usize, start: usize, end: usize) -> usize {
        let end = end.min(self.width);
        if start >= end || y >= self.height {
            return 0;
        }
        let row = &self.bits[y * self.words..(y + 1) * self.words];
        let (first, last) = (start / 64, (end - 1) / 64);
        (first..=last)
            .map(|w| {
                let lo = if w == first { start % 64 } else { 0 };
                let hi = if w == last { (end - 1) % 64 + 1 } else { 64 };
                (row[w] & ones(lo, hi)).count_ones() as usize
            })
            .sum()
    }

    pub fn count(&self) -> usize {
        self.bits.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.bits.iter().all(|&w| w == 0)
    }

    /// Runs of set pixels, row by row, left to right.
    pub fn runs(&self) -> Vec<Run> {
        let mut runs = Vec::new();
        for y in 0..self.height {
            self.row_runs(y, &mut runs);
        }
        runs
    }

    pub(crate) fn row_runs(&self, y: usize, out: &mut Vec<Run>) {
        let row = &self.bits[y * self.words..(y + 1) * self.words];
        let mut x = 0;
        while x < self.width {
            // Skip to the next set bit, a word at a time.
            let w = x / 64;
            let word = row[w] & !((1u64 << (x % 64)) - 1);
            if word == 0 {
                x = (w + 1) * 64;
                continue;
            }
            let start = w * 64 + word.trailing_zeros() as usize;
            // Then to the next clear bit.
            let mut end = start;
            loop {
                let w = end / 64;
                if w >= self.words {
                    break;
                }
                let inverted = !row[w] & !((1u64 << (end % 64)) - 1);
                if inverted == 0 {
                    end = (w + 1) * 64;
                } else {
                    end = w * 64 + inverted.trailing_zeros() as usize;
                    break;
                }
            }
            let end = end.min(self.width);
            out.push(Run { row: y as u32, start: start as u32, end: end as u32 });
            x = end;
        }
    }

    /// Pixels set in both.
    pub fn and(&self, other: &LayerMask) -> LayerMask {
        self.zip(other, |a, b| a & b)
    }

    /// Pixels set in either.
    pub fn or(&self, other: &LayerMask) -> LayerMask {
        self.zip(other, |a, b| a | b)
    }

    /// Pixels set here but not in `other`.
    pub fn and_not(&self, other: &LayerMask) -> LayerMask {
        self.zip(other, |a, b| a & !b)
    }

    fn zip(&self, other: &LayerMask, f: impl Fn(u64, u64) -> u64) -> LayerMask {
        assert_eq!((self.width, self.height), (other.width, other.height), "masks of different sizes");
        let bits = self.bits.iter().zip(&other.bits).map(|(&a, &b)| f(a, b)).collect();
        LayerMask { bits, ..*self }
    }

    /// Grown by one pixel in all eight directions.
    pub fn dilate(&self) -> LayerMask {
        let mut out = LayerMask::new(self.width, self.height);
        let words = self.words;
        // First the rows above and below, then one pixel left and right.
        let mut column = vec![0u64; words];
        for y in 0..self.height {
            for w in 0..words {
                let mut v = self.bits[y * words + w];
                if y > 0 {
                    v |= self.bits[(y - 1) * words + w];
                }
                if y + 1 < self.height {
                    v |= self.bits[(y + 1) * words + w];
                }
                column[w] = v;
            }
            for w in 0..words {
                let left = if w > 0 { column[w - 1] >> 63 } else { 0 };
                let right = if w + 1 < words { column[w + 1] << 63 } else { 0 };
                out.bits[y * words + w] = column[w] | (column[w] << 1) | left | (column[w] >> 1) | right;
            }
            // Bits past the width stay clear.
            if !self.width.is_multiple_of(64) {
                out.bits[y * words + words - 1] &= ones(0, self.width % 64);
            }
        }
        out
    }

    /// Bounds of the set pixels: (min x, min y, max x, max y), inclusive.
    pub fn bounds(&self) -> Option<(usize, usize, usize, usize)> {
        let mut found: Option<(usize, usize, usize, usize)> = None;
        for y in 0..self.height {
            let row = &self.bits[y * self.words..(y + 1) * self.words];
            let Some(first) = row.iter().position(|&w| w != 0) else { continue };
            let last = row.iter().rposition(|&w| w != 0).unwrap();
            let x0 = first * 64 + row[first].trailing_zeros() as usize;
            let x1 = last * 64 + 63 - row[last].leading_zeros() as usize;
            found = Some(match found {
                None => (x0, y, x1, y),
                Some((a, b, c, _)) => (a.min(x0), b, c.max(x1), y),
            });
        }
        found
    }

    /// The window of `width` × `height` pixels whose lower-left pixel is (x0, y0);
    /// parts outside this mask stay clear.
    pub fn crop(&self, x0: usize, y0: usize, width: usize, height: usize) -> LayerMask {
        let mut out = LayerMask::new(width, height);
        let mut runs = Vec::new();
        for y in y0..(y0 + height).min(self.height) {
            runs.clear();
            self.row_runs(y, &mut runs);
            for r in &runs {
                let (s, e) = ((r.start as usize).max(x0), (r.end as usize).min(x0 + width));
                if s < e {
                    out.set_range(y - y0, s - x0, e - x0);
                }
            }
        }
        out
    }
}

/// Bits `lo..hi` of a word set.
fn ones(lo: usize, hi: usize) -> u64 {
    let upper = if hi >= 64 { u64::MAX } else { (1u64 << hi) - 1 };
    upper & !((1u64 << lo) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_across_word_boundaries() {
        let mut m = LayerMask::new(200, 3);
        m.set_range(1, 60, 130);
        m.set_range(1, 190, 400);
        assert_eq!(m.count(), 70 + 10);
        assert_eq!(m.count_range(1, 0, 200), 80);
        assert_eq!(m.count_range(1, 63, 65), 2);
        assert_eq!(m.count_range(1, 129, 191), 2);
        assert!(m.get(60, 1) && m.get(129, 1) && !m.get(130, 1) && !m.get(59, 1));
        assert_eq!(m.runs(), vec![Run { row: 1, start: 60, end: 130 }, Run { row: 1, start: 190, end: 200 }]);
        m.set(64, 1, false);
        assert_eq!(m.runs().len(), 3);
    }

    #[test]
    fn dilation_bounds_and_crop() {
        let mut m = LayerMask::new(130, 5);
        m.set(63, 2, true);
        m.set(64, 2, true);
        m.set(129, 4, true);
        let d = m.dilate();
        // 4 × 3 around the pair, 2 × 2 in the corner.
        assert_eq!(d.count(), 12 + 4);
        assert!(d.get(62, 1) && d.get(65, 3) && !d.get(66, 2) && !d.get(61, 2));
        assert!(d.get(128, 3) && d.get(129, 3));
        assert_eq!(m.bounds(), Some((63, 2, 129, 4)));
        assert_eq!(LayerMask::new(10, 10).bounds(), None);
        let c = d.crop(60, 1, 8, 3);
        assert_eq!((c.width(), c.height(), c.count()), (8, 3, 12));
        assert!(c.get(2, 0) && c.get(5, 2));
        // A window reaching past the mask is clear there.
        assert_eq!(m.crop(120, 3, 20, 5).count(), 1);
    }

    #[test]
    fn full_rows_and_set_operations() {
        let mut a = LayerMask::new(128, 2);
        a.set_range(0, 0, 128);
        assert_eq!(a.runs(), vec![Run { row: 0, start: 0, end: 128 }]);
        let mut b = LayerMask::new(128, 2);
        b.set_range(0, 100, 128);
        b.set_range(1, 0, 10);
        assert_eq!(a.and(&b).count(), 28);
        assert_eq!(a.or(&b).count(), 138);
        assert_eq!(a.and_not(&b).count(), 100);
    }
}
