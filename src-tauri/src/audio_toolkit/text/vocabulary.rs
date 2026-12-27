//! Matching primitives for normalized ASCII vocabulary keys.

/// Pack the first letter and three zero-padded Soundex digits into one word.
/// Match natural 0.5's variant: the first letter stays literal and does not
/// suppress a following consonant from the same group.
pub(super) fn soundex_code(key: &str) -> Option<u32> {
    if !key.bytes().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut letters = key.bytes();
    let mut code = [letters.next()?, 0, 0, 0];
    let mut next = 1;
    let mut previous = 0;
    for letter in letters {
        let digit = match letter {
            b'b' | b'f' | b'p' | b'v' => 1,
            b'c' | b'g' | b'j' | b'k' | b'q' | b's' | b'x' | b'z' => 2,
            b'd' | b't' => 3,
            b'l' => 4,
            b'm' | b'n' => 5,
            b'r' => 6,
            b'h' | b'w' => continue, // Unlike vowels, these don't break a run.
            _ => 0,
        };
        if digit != 0 && digit != previous {
            code[next] = digit;
            next += 1;
            if next == code.len() {
                break;
            }
        }
        previous = digit;
    }
    Some(u32::from_be_bytes(code))
}

/// Myers' bit-vector Levenshtein algorithm. Each candidate position occupies
/// one bit. Dictionary keys stream through the masks and may exceed 64 bytes.
pub(super) struct Candidate {
    masks: [u64; 128],
    len: usize,
}

impl Candidate {
    pub(super) const MAX_LEN: usize = 50;

    pub(super) fn new(key: &str) -> Option<Self> {
        if key.len() > Self::MAX_LEN || !super::is_supported_fuzzy_key(key) {
            return None;
        }
        let mut masks = [0; 128];
        for (position, byte) in key.bytes().enumerate() {
            masks[byte as usize] |= 1 << position;
        }
        Some(Self {
            masks,
            len: key.len(),
        })
    }

    /// The caller has already filtered dictionary keys to ASCII.
    pub(super) fn distance(&self, key: &str) -> usize {
        debug_assert!(key.is_ascii());
        let last = 1u64 << (self.len - 1);
        let mut score = self.len;
        // Positive and negative vertical differences in the current DP column.
        let mut positive = !0u64;
        let mut negative = 0;
        for byte in key.bytes() {
            let equal = self.masks[byte as usize];
            let vertical = equal | negative;
            // Carry propagation extends matches through runs of positive bits.
            let horizontal = (((equal & positive).wrapping_add(positive)) ^ positive) | equal;
            let plus = negative | !(horizontal | positive);
            let minus = positive & horizontal;
            score += usize::from(plus & last != 0);
            score -= usize::from(minus & last != 0);

            let plus = (plus << 1) | 1;
            positive = (minus << 1) | !(vertical | plus);
            negative = plus & vertical;
        }
        score
    }
}
