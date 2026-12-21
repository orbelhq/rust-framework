use std::cmp::Ordering;
use std::fmt;

use http::Uri;
use http::uri::Scheme;
use serde_json::Value;

use super::field::{Measured, Textual};

/// A rule that the value of a field follows. A rule that does not fit the type of its field does not compile.
pub struct Rule<T> {
    bound: i64,
    holds: fn(&T, i64) -> bool,
    message: fn(i64) -> String,
    /// The keyword of JSON Schema that says the same.
    keyword: &'static str,
    value: fn(i64) -> Value,
}

impl<T: Textual> Rule<T> {
    /// The text is an email address.
    #[must_use]
    pub const fn email() -> Self {
        Self {
            bound: 0,
            holds: |value, _| is_email(value.text()),
            message: |_| String::from("must be a valid email address"),
            keyword: "format",
            value: |_| Value::from("email"),
        }
    }

    /// The text is an absolute `http` or `https` URL.
    #[must_use]
    pub const fn url() -> Self {
        Self {
            bound: 0,
            holds: |value, _| is_web_url(value.text()),
            message: |_| String::from("must be a valid http or https URL"),
            keyword: "format",
            value: |_| Value::from("uri"),
        }
    }
}

impl<T: Measured> Rule<T> {
    /// The size is `bound` or more.
    #[must_use]
    pub const fn min(bound: i64) -> Self {
        Self {
            bound,
            holds: |value, bound| value.compare(bound).is_some_and(Ordering::is_ge),
            message: |bound| format!("must be at least {bound}{}", T::UNIT),
            keyword: T::MINIMUM,
            value: Value::from,
        }
    }

    /// The size is `bound` or less.
    #[must_use]
    pub const fn max(bound: i64) -> Self {
        Self {
            bound,
            holds: |value, bound| value.compare(bound).is_some_and(Ordering::is_le),
            message: |bound| format!("must be at most {bound}{}", T::UNIT),
            keyword: T::MAXIMUM,
            value: Value::from,
        }
    }
}

impl<T> Rule<T> {
    /// The keyword of JSON Schema for the rule, with its value.
    pub(super) fn keyword(&self) -> (&'static str, Value) {
        (self.keyword, (self.value)(self.bound))
    }

    /// What the value breaks, if it does.
    pub(super) fn breach(&self, value: &T) -> Option<String> {
        (!(self.holds)(value, self.bound)).then(|| (self.message)(self.bound))
    }
}

impl<T> fmt::Debug for Rule<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Rule").field(&(self.message)(self.bound)).finish()
    }
}

/// One `@` between a local part and a domain name with a dot, in the characters that mail servers accept unquoted.
fn is_email(text: &str) -> bool {
    text.split_once('@').is_some_and(|(local, domain)| is_local_part(local) && is_domain(domain))
}

fn is_local_part(local: &str) -> bool {
    let atoms = local.split('.').all(|atom| !atom.is_empty() && atom.chars().all(is_atom_character));

    atoms && local.len() <= 64
}

fn is_atom_character(character: char) -> bool {
    character.is_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(character)
}

fn is_domain(domain: &str) -> bool {
    domain.contains('.') && domain.split('.').all(is_domain_label)
}

/// Letters, digits and dashes, without a dash at either end.
fn is_domain_label(label: &str) -> bool {
    let edges = [label.chars().next(), label.chars().next_back()];
    let whole = edges.iter().all(|edge| edge.is_some_and(char::is_alphanumeric));

    whole && label.chars().all(|character| character.is_alphanumeric() || character == '-')
}

fn is_web_url(text: &str) -> bool {
    let url = text.parse::<Uri>().unwrap_or_default();
    let web = [Some(&Scheme::HTTP), Some(&Scheme::HTTPS)].contains(&url.scheme());

    web && url.host().is_some_and(|host| !host.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{Rule, is_email, is_web_url};

    #[test]
    fn accepts_email_addresses_only() {
        let valid = ["ada@example.com", "ada.l+news@mail.example.co.uk", "zoé@exemple.fr"];
        let invalid = [
            "ada",
            "ada@",
            "@example.com",
            "ada@localhost",
            "ada@-a.com",
            "ada@a-.com",
            "a b@example.com",
            "ada@example..com",
            ".ada@example.com",
            "ada@exa mple.com",
            "a@b@example.com",
        ];

        assert_eq!(valid.map(is_email), [true; 3]);
        assert_eq!(invalid.map(is_email), [false; 11]);
        assert!(!is_email(&format!("{}@example.com", "a".repeat(65))));
    }

    #[test]
    fn accepts_absolute_web_urls_only() {
        assert_eq!(["https://orbelhq.com/docs?page=1", "http://127.0.0.1:8000"].map(is_web_url), [true; 2]);
        assert_eq!(["javascript:alert(1)", "/docs", "ftp://orbelhq.com", "https://"].map(is_web_url), [false; 4]);
    }

    #[test]
    fn shows_what_it_expects() {
        assert_eq!(format!("{:?}", Rule::<String>::max(80)), "Rule(\"must be at most 80 characters\")");
    }
}
