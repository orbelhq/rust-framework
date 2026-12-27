use std::iter;

use orbel::Pool;

use crate::field::Field;
use crate::names::Names;

/// What the SQL of a database writes its own way.
pub(crate) struct Dialect {
    id: &'static str,
    moment: &'static str,
    quote: char,
    /// A text of more than 64 KB.
    long: &'static str,
}

#[cfg(feature = "sqlite")]
const SQLITE: Dialect =
    Dialect { id: "INTEGER PRIMARY KEY AUTOINCREMENT", moment: "TIMESTAMP", quote: '"', long: "TEXT" };
#[cfg(feature = "postgres")]
const POSTGRES: Dialect =
    Dialect { id: "BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY", moment: "TIMESTAMPTZ", quote: '"', long: "TEXT" };
#[cfg(feature = "mysql")]
const MYSQL: Dialect =
    Dialect { id: "BIGINT AUTO_INCREMENT PRIMARY KEY", moment: "DATETIME(6)", quote: '`', long: "MEDIUMTEXT" };

impl Dialect {
    pub(crate) const fn of(pool: &Pool) -> Self {
        match pool {
            #[cfg(feature = "sqlite")]
            Pool::Sqlite(_) => SQLITE,
            #[cfg(feature = "postgres")]
            Pool::Postgres(_) => POSTGRES,
            #[cfg(feature = "mysql")]
            Pool::MySql(_) => MYSQL,
        }
    }

    /// The statement that creates the table of a domain.
    pub(crate) fn table(&self, names: &Names, fields: &[Field]) -> String {
        let columns = fields.iter().map(|field| self.column(field));
        let columns: Vec<String> = iter::once(format!("    id {}", self.id)).chain(columns).collect();

        format!("CREATE TABLE {} (\n{}\n);\n", names.module, columns.join(",\n"))
    }

    /// The SQL of the table of the idempotent routes. On `MySQL`, a `TEXT` ends at 64 KB.
    pub(crate) fn keys(&self) -> String {
        let columns = [
            "id VARCHAR(64) PRIMARY KEY",
            "fingerprint VARCHAR(64) NOT NULL",
            "owner VARCHAR(32) NOT NULL",
            "expires_at BIGINT NOT NULL",
            &format!("response {} NOT NULL", self.long),
        ]
        .join(",\n    ");
        let index = "CREATE INDEX idempotency_keys_expires_at ON idempotency_keys (expires_at);";

        format!("CREATE TABLE idempotency_keys (\n    {columns}\n);\n{index}\n")
    }

    /// The name is quoted: it can be a word of SQL, such as `order`.
    fn column(&self, field: &Field) -> String {
        let Self { quote, moment, .. } = self;
        let kind = field.column().unwrap_or_else(|| (*moment).to_owned());
        let needed = if field.optional { "" } else { " NOT NULL" };

        format!("    {quote}{}{quote} {kind}{needed}", field.name)
    }
}
