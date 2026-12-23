use futures_util::FutureExt;
use futures_util::future::BoxFuture;

use super::{Fake, Storage};
use crate::domain::DomainError;

/// What a seed fills the tables with, for `orbel db seed`.
///
/// ```
/// use orbel::{DomainError, Seeder};
/// # struct UserService;
/// # impl UserService {
/// #     fn new(_: &orbel::Storage) -> Self { Self }
/// #     async fn create(&self, _email: String, _name: String) -> Result<(), DomainError> { Ok(()) }
/// # }
///
/// async fn users(seeder: &mut Seeder) -> Result<(), DomainError> {
///     let users = UserService::new(seeder.storage());
///
///     seeder
///         .add("users", 20, |fake, number| users.create(format!("user{number}@example.com"), fake.name()))
///         .await
/// }
/// ```
#[derive(Debug)]
pub struct Seeder {
    storage: Storage,
    fake: Fake,
    counts: Vec<(String, u32)>,
}

impl Seeder {
    /// The tables of the API, for the services that create the rows.
    #[must_use]
    pub const fn storage(&self) -> &Storage {
        &self.storage
    }

    /// Creates some rows under a name, one after the other, each from the fake values and its number, from 1.
    ///
    /// # Errors
    ///
    /// That of the first row refused, where it stops.
    pub async fn add<T, Row: Future<Output = Result<T, DomainError>>>(
        &mut self,
        name: &str,
        count: u32,
        mut create: impl FnMut(&mut Fake, u32) -> Row,
    ) -> Result<(), DomainError> {
        for number in 1..=count {
            create(&mut self.fake, number).await?;
        }

        self.counts.push((name.to_owned(), count));
        Ok(())
    }
}

/// The rows of a domain for development: a function such as `async fn users(seeder: &mut Seeder) -> Result<(),
/// DomainError>`.
pub trait Seed<'run>: Send + Sync {
    /// Adds the rows.
    fn run(&self, seeder: &'run mut Seeder) -> BoxFuture<'run, Result<(), DomainError>>;
}

impl<'run, F, Rows> Seed<'run> for F
where
    F: Fn(&'run mut Seeder) -> Rows + Send + Sync,
    Rows: Future<Output = Result<(), DomainError>> + Send + 'run,
{
    fn run(&self, seeder: &'run mut Seeder) -> BoxFuture<'run, Result<(), DomainError>> {
        self(seeder).boxed()
    }
}

/// The seeds of an API, in their order.
pub(crate) type Seeds = Vec<Box<dyn for<'run> Seed<'run>>>;

/// Runs the seeds in one transaction, and gives the number of rows of each name.
pub(crate) async fn seed(storage: &Storage, seeds: &Seeds) -> Result<Vec<(String, u32)>, DomainError> {
    let transaction = storage.begin().await?;
    let mut seeder = Seeder { storage: transaction.storage().clone(), fake: Fake::default(), counts: Vec::new() };

    for seed in seeds {
        seed.run(&mut seeder).await?;
    }

    transaction.commit().await?;
    Ok(seeder.counts)
}
