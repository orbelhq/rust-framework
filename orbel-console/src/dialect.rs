use std::iter;

use orbel::Pool;

use crate::field::Field;
use crate::names::Names;

/// What the SQL of a database writes its own way.
pub(crate) struct Dialect {
    id: &'static str,
    moment: &'static str,
    quote: char,
}

const SQLITE: Dialect = Dialect { id: "INTEGER PRIMARY KEY AUTOINCREMENT", moment: "TIMESTAMP", quote: '"' };
const POSTGRES: Dialect =
    Dialect { id: "BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY", moment: "TIMESTAMPTZ", quote: '"' };
const MYSQL: Dialect = Dialect { id: "BIGINT AUTO_INCREMENT PRIMARY KEY", moment: "DATETIME(6)", quote: '`' };

impl Dialect {
    pub(crate) const fn of(pool: &Pool) -> Self {
        match pool {
            Pool::Sqlite(_) => SQLITE,
            Pool::Postgres(_) => POSTGRES,
            Pool::MySql(_) => MYSQL,
        }
    }

    /// The statement that creates the table of a domain.
    pub(crate) fn table(&self, names: &Names, fields: &[Field]) -> String {
        let columns = fields.iter().map(|field| self.column(field));
        let columns: Vec<String> = iter::once(format!("    id {}", self.id)).chain(columns).collect();

        format!("CREATE TABLE {} (\n{}\n);\n", names.module, columns.join(",\n"))
    }

    /// The name is quoted: it can be a word of SQL, such as `order`.
    fn column(&self, field: &Field) -> String {
        let Self { quote, moment, .. } = self;
        let kind = field.column().unwrap_or_else(|| (*moment).to_owned());
        let needed = if field.optional { "" } else { " NOT NULL" };

        format!("    {quote}{}{quote} {kind}{needed}", field.name)
    }
}
