//! The word vectors built into the app: words used alike point the same way, so "hacker" is
//! near "security". Read from the binary as they are, without unpacking them; the file and where
//! it comes from are described in `script/make-word-vectors.py`.

static FILE: &[u8] = include_bytes!("../assets/words.bin");
const HEADER: usize = 16;

/// What a word means, as a direction of length 1.
pub(crate) type Vector = Vec<f32>;

/// How alike two words are: 1 is the same, about 0 has nothing to do with it.
pub(crate) fn likeness(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

#[derive(Clone, Copy)]
pub(crate) struct Words {
    count: usize,
    dimensions: usize,
    ends: &'static [u8],
    text: &'static [u8],
    lengths: &'static [u8],
    directions: &'static [u8],
}

impl Words {
    pub(crate) fn load() -> Self {
        let number = |at: usize| read_u32(FILE, at);
        assert_eq!(&FILE[..8], b"WORDS1\0\0", "assets/words.bin");
        let (count, dimensions) = (number(8), number(12));
        let (ends, rest) = FILE[HEADER..].split_at(count * 4);
        let (text, rest) = rest.split_at(read_u32(ends, (count - 1) * 4));
        let (lengths, directions) = rest.split_at(count);
        assert_eq!(directions.len(), count * dimensions / 2, "assets/words.bin");
        Self {
            count,
            dimensions,
            ends,
            text,
            lengths,
            directions,
        }
    }

    fn piece(&self, index: usize) -> &'static [u8] {
        let start = match index {
            0 => 0,
            _ => read_u32(self.ends, (index - 1) * 4),
        };
        &self.text[start..read_u32(self.ends, index * 4)]
    }

    fn find(&self, piece: &[u8]) -> Option<usize> {
        let (mut low, mut high) = (0, self.count);
        while low < high {
            let middle = usize::midpoint(low, high);
            match self.piece(middle).cmp(piece) {
                std::cmp::Ordering::Equal => return Some(middle),
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
            }
        }
        None
    }

    /// Whether `word` (in lower case) is in the table itself, not only made of pieces that are.
    pub(crate) fn knows(&self, word: &str) -> bool {
        self.find(word.as_bytes()).is_some()
    }

    /// The pieces `word` (in lower case) is made of, the longest first ones; `None` when it has
    /// letters the table lacks.
    fn pieces(&self, word: &str) -> Option<Vec<usize>> {
        let mut pieces = Vec::new();
        let mut rest = word.as_bytes();
        while !rest.is_empty() {
            let (index, length) = (1..=rest.len()).rev().find_map(|length| {
                let index = if pieces.is_empty() {
                    self.find(&rest[..length])
                } else {
                    self.find(&[b"##", &rest[..length]].concat())
                };
                Some((index?, length))
            })?;
            pieces.push(index);
            rest = &rest[length..];
        }
        Some(pieces)
    }

    /// What `word` (in lower case) means, put together from its pieces when it isn't in the
    /// table. `None` for what is no word: letters the table lacks, or hardly two that belong
    /// together.
    pub(crate) fn vector(&self, word: &str) -> Option<Vector> {
        let pieces = self.pieces(word)?;
        if pieces.len() > 1 && word.len() < pieces.len() * 2 {
            return None;
        }
        let mut sum = vec![0.; self.dimensions];
        for index in pieces {
            self.add(index, &mut sum);
        }
        let length = likeness(&sum, &sum).sqrt();
        (length > 0.).then(|| sum.iter().map(|number| number / length).collect())
    }

    fn add(&self, index: usize, sum: &mut [f32]) {
        let size = self.dimensions / 2;
        let packed = &self.directions[index * size..][..size];
        let unpacked = packed
            .iter()
            .flat_map(|byte| [byte & 0xf, byte >> 4])
            .map(|half| f32::from(half) - 8.);
        let squares: f32 = unpacked.clone().map(|number| number * number).sum();
        let scale = f32::from(self.lengths[index]) / squares.sqrt().max(1.);
        for (sum, number) in sum.iter_mut().zip(unpacked) {
            *sum += number * scale;
        }
    }
}

fn read_u32(bytes: &[u8], at: usize) -> usize {
    let mut number = [0; 4];
    number.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(number) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alike(a: &str, b: &str) -> f32 {
        let words = Words::load();
        likeness(
            &words.vector(a).expect("a vector"),
            &words.vector(b).expect("a vector"),
        )
    }

    #[test]
    fn words_used_alike_are_near() {
        for (word, near, far) in [
            ("security", "protect", "banana"),
            ("picture", "photo", "server"),
            ("laptop", "computer", "wedding"),
        ] {
            assert!(
                alike(word, near) > alike(word, far) + 0.2,
                "{word} is nearer to {near} than to {far}"
            );
        }
        assert!((alike("font", "font") - 1.).abs() < 1e-4);
    }

    #[test]
    fn unknown_words_are_put_together() {
        let words = Words::load();
        assert!(words.knows("server") && !words.knows("chatgpt"));
        assert!(words.vector("chatgpt").is_some(), "from pieces");
        assert!(words.vector("zzxqy").is_none(), "no word");
        assert!(words.vector("østers").is_none(), "no such letters");
    }
}
