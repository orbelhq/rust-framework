use schemars::JsonSchema;
use serde::Serialize;

/// The page that a list asks for, read from `?page=2&per_page=20`: page 1 of 20 records by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paging {
    number: u32,
    size: u32,
}

impl Paging {
    /// The records of a page when `?per_page=` is missing.
    pub const DEFAULT_SIZE: u32 = 20;
    /// The most records of a page.
    pub const MAX_SIZE: u32 = 100;

    /// The last page that a client may ask for.
    pub const MAX_NUMBER: u32 = 1_000_000_000;

    /// The page `number`, from 1 to [`MAX_NUMBER`](Self::MAX_NUMBER), of `size` records, from 1 to
    /// [`MAX_SIZE`](Self::MAX_SIZE); `None` out of range.
    #[must_use]
    pub fn new(number: u32, size: u32) -> Option<Self> {
        let in_range = (1..=Self::MAX_NUMBER).contains(&number) && (1..=Self::MAX_SIZE).contains(&size);

        in_range.then_some(Self { number, size })
    }

    /// The number of records before the page, as the `OFFSET` of a query takes it.
    #[must_use]
    pub fn offset(self) -> i64 {
        i64::from(self.number - 1) * i64::from(self.size)
    }

    /// The most records that the page holds, as the `LIMIT` of a query takes it.
    #[must_use]
    pub fn limit(self) -> i64 {
        i64::from(self.size)
    }

    /// The position of the page in a list of `total` records, as `COUNT(*)` gives it: a negative total counts as 0.
    #[must_use]
    pub fn meta(self, total: i64) -> Meta {
        let total = u64::try_from(total).unwrap_or_default();
        let last_page = total.div_ceil(u64::from(self.size)).max(1);

        Meta { page: self.number, per_page: self.size, total, last_page }
    }
}

impl Default for Paging {
    fn default() -> Self {
        Self { number: 1, size: Self::DEFAULT_SIZE }
    }
}

/// The position of a page in its list, answered as `meta`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "PageMeta")]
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
        let meta = paging.meta(i64::try_from(whole.len()).unwrap_or(i64::MAX));
        let offset = usize::try_from(paging.offset()).unwrap_or(usize::MAX);
        let size = usize::try_from(paging.size).unwrap_or(usize::MAX);

        Self { records: whole.into_iter().skip(offset).take(size).collect(), meta }
    }

    /// The records of the page, such as to read what each one refers to in one query.
    #[must_use]
    pub fn records(&self) -> &[T] {
        &self.records
    }

    /// The position of the page in its list.
    #[must_use]
    pub const fn meta(&self) -> Meta {
        self.meta
    }

    /// The records alone, to answer them in another form.
    #[must_use]
    pub fn into_records(self) -> Vec<T> {
        self.records
    }

    /// The same page with each record converted, such as a model into its public JSON: `page.map(UserView::from)`.
    #[must_use]
    pub fn map<U>(self, convert: impl FnMut(T) -> U) -> Page<U> {
        Page { records: self.records.into_iter().map(convert).collect(), meta: self.meta }
    }
}
