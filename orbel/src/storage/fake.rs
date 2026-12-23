use sha2::{Digest, Sha256};

const FIRST_NAMES: [&str; 12] =
    ["Ada", "Alan", "Amina", "Grace", "Hassan", "Ines", "Kofi", "Linus", "Mei", "Noor", "Omar", "Sofia"];
const LAST_NAMES: [&str; 10] =
    ["Diallo", "Hopper", "Kim", "Lovelace", "Martin", "Mensah", "Nguyen", "Silva", "Tanaka", "Turing"];
const WORDS: [&str; 18] = [
    "alpha", "blue", "cloud", "delta", "east", "field", "green", "harbor", "island", "light", "north", "ocean",
    "paper", "river", "stone", "tower", "valley", "wind",
];
/// The days of each month of 2026.
const MONTHS: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// Plausible values for the seeds. They are the same in the same order each time, so that a seeded database is the same
/// on every machine.
///
/// ```
/// use orbel::Fake;
///
/// assert_eq!(Fake::default().name(), Fake::default().name());
/// ```
#[derive(Debug, Default)]
pub struct Fake {
    /// How many values were asked.
    count: u64,
}

impl Fake {
    /// A first and a last name: `Grace Hopper`.
    pub fn name(&mut self) -> String {
        format!("{} {}", self.word_of(&FIRST_NAMES), self.word_of(&LAST_NAMES))
    }

    /// An address at example.com: `ada.42@example.com`.
    pub fn email(&mut self) -> String {
        format!("{}.{}@example.com", self.word_of(&FIRST_NAMES).to_lowercase(), self.number(1, 9999))
    }

    /// A word: `river`.
    pub fn word(&mut self) -> &'static str {
        self.word_of(&WORDS)
    }

    /// A sentence of some words: `Blue river stone.`
    pub fn sentence(&mut self, length: usize) -> String {
        let text = (0..length).map(|_| self.word()).collect::<Vec<_>>().join(" ");
        let (first, rest) = text.split_at(text.len().min(1));

        format!("{}{rest}.", first.to_uppercase())
    }

    /// An integer from the lowest to the highest, both included. The lowest when the two are in the wrong order.
    pub fn number(&mut self, lowest: i64, highest: i64) -> i64 {
        let choices = highest.saturating_sub(lowest).unsigned_abs().saturating_add(1);

        lowest.saturating_add_unsigned(self.below(if highest < lowest { 1 } else { choices }))
    }

    /// `true` or `false`.
    pub fn boolean(&mut self) -> bool {
        self.below(2) == 1
    }

    /// A day of 2026: `2026-03-14`.
    pub fn date(&mut self) -> String {
        let mut days = MONTHS.iter().zip(1..).flat_map(|(days, month)| (1..=*days).map(move |day| (month, day)));
        let chosen = usize::try_from(self.below(365)).unwrap_or_default();
        let (month, day): (u32, u32) = days.nth(chosen).unwrap_or((1, 1));

        format!("2026-{month:02}-{day:02}")
    }

    /// One of the values, `None` when there is none: `fake.pick(&["draft", "published"])`.
    pub fn pick<'values, T>(&mut self, values: &'values [T]) -> Option<&'values T> {
        let count = u64::try_from(values.len()).unwrap_or(u64::MAX);

        values.get(usize::try_from(self.below(count.max(1))).ok()?)
    }

    fn word_of(&mut self, words: &[&'static str]) -> &'static str {
        self.pick(words).copied().unwrap_or_default()
    }

    /// A number under the limit, from the SHA-256 of the count: the same sequence each time.
    fn below(&mut self, limit: u64) -> u64 {
        self.count += 1;
        let digest = Sha256::digest(self.count.to_be_bytes());
        let number = digest.iter().take(8).fold(0, |number: u64, byte| number << 8 | u64::from(*byte));

        number % 2_147_483_647 % limit
    }
}
