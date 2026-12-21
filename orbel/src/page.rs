use serde::Serialize;

/// The records of a page when `?per_page=` is missing.
const DEFAULT_SIZE: u32 = 20;

/// The page that a list asks for, read from `?page=2&per_page=20`: page 1 of 20 records by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paging {
    number: u32,
    size: u32,
}

impl Paging {
    /// The most records of a page.
    pub const MAX_SIZE: u32 = 100;

    /// The page `number`, from 1, of `size` records, from 1 to [`MAX_SIZE`](Self::MAX_SIZE); `None` out of range.
    #[must_use]
    pub fn new(number: u32, size: u32) -> Option<Self> {
        let in_range = number >= 1 && (1..=Self::MAX_SIZE).contains(&size);

        in_range.then_some(Self { number, size })
    }

    /// The number of records before the page.
    #[must_use]
    pub fn offset(self) -> u64 {
        u64::from(self.number - 1) * u64::from(self.size)
    }

    /// The most records that the page holds.
    #[must_use]
    pub const fn limit(self) -> u32 {
        self.size
    }

    /// The position of the page in a list of `total` records.
    #[must_use]
    pub fn meta(self, total: u64) -> Meta {
        let last_page = total.div_ceil(u64::from(self.size)).max(1);

        Meta { page: self.number, per_page: self.size, total, last_page }
    }
}

impl Default for Paging {
    fn default() -> Self {
        Self { number: 1, size: DEFAULT_SIZE }
    }
}

/// The position of a page in its list, answered as `meta`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Meta {
    /// The number of the page, from 1.
    pub page: u32,
    /// The most records of a page.
    pub per_page: u32,
    /// The records of the whole list.
    pub total: u64,
    /// The number of the last page: 1 for an empty list.
    pub last_page: u64,
}

/// The records of a page and its position: a `200` with `{"data": [...], "meta": {...}}`.
#[derive(Debug, Clone, Serialize)]
pub struct Page<T> {
    #[serde(rename = "data")]
    records: Vec<T>,
    meta: Meta,
}

impl<T> Page<T> {
    /// A page of `records`, whose position [`Paging::meta`] gives.
    #[must_use]
    pub const fn new(records: Vec<T>, meta: Meta) -> Self {
        Self { records, meta }
    }

    /// The page that `paging` asks for of `whole`, a list that is already in memory: O(n) in the length of the list.
    ///
    /// ```
    /// use orbel::{Page, Paging};
    ///
    /// let names = Page::cut(vec!["Ada", "Alan"], Paging::default());
    /// ```
    #[must_use]
    pub fn cut(whole: Vec<T>, paging: Paging) -> Self {
        let meta = paging.meta(u64::try_from(whole.len()).unwrap_or(u64::MAX));
        let offset = usize::try_from(paging.offset()).unwrap_or(usize::MAX);
        let size = usize::try_from(paging.size).unwrap_or(usize::MAX);

        Self { records: whole.into_iter().skip(offset).take(size).collect(), meta }
    }

    /// The same page with each record converted, such as a model into its public JSON: `page.map(UserView::from)`.
    #[must_use]
    pub fn map<U>(self, convert: impl FnMut(T) -> U) -> Page<U> {
        Page { records: self.records.into_iter().map(convert).collect(), meta: self.meta }
    }
}
