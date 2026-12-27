//! Which statement works on an index beside the queries of its table.

use std::iter::successors;

/// Tells whether the SQL starts with `CREATE INDEX CONCURRENTLY`, or the same with `DROP` or `REINDEX`. `PostgreSQL`
/// runs it alone, so nothing comes before it but comments.
pub(super) fn is_concurrent(sql: &str) -> bool {
    let mut tokens = tokens(sql).filter(|token| !token.eq_ignore_ascii_case("UNIQUE"));

    match tokens.next().unwrap_or_default().to_ascii_uppercase().as_str() {
        "CREATE" | "DROP" => tokens.nth(1).is_some_and(is_option),
        "REINDEX" => is_beside(&tokens.collect::<Vec<_>>()),
        _ => false,
    }
}

const fn is_option(token: &str) -> bool {
    token.eq_ignore_ascii_case("CONCURRENTLY")
}

/// Tells whether what follows `REINDEX` names the option once, after the kind of what it builds again, or in the
/// parentheses. There, a value such as `FALSE` can end it: one with a value does not count.
fn is_beside(tokens: &[&str]) -> bool {
    let parts: Vec<_> = tokens.split(|token| is_option(token)).collect();
    let [before, after] = parts[..] else { return false };
    let is_in_parentheses = before.contains(&"(") && !before.contains(&")");

    !is_in_parentheses || after.first().is_some_and(|next| [",", ")"].contains(next))
}

/// The words and the signs of the SQL, without its comments. A name in quotes keeps them.
fn tokens(sql: &str) -> impl Iterator<Item = &str> {
    successors(Some(token(sql)), |(_, rest)| Some(token(rest)))
        .map(|(token, _)| token)
        .take_while(|one| !one.is_empty())
}

/// The first word or sign, and what follows it.
fn token(sql: &str) -> (&str, &str) {
    let sql = after_comments(sql);
    let sign = sql.chars().next().map_or(0, char::len_utf8);
    let word = sql.find(|letter: char| !(letter.is_alphanumeric() || "_\"".contains(letter))).unwrap_or(sql.len());

    sql.split_at(word.max(sign))
}

fn after_comments(sql: &str) -> &str {
    let sql = sql.trim_start();

    if let Some(comment) = sql.strip_prefix("--") {
        return after_comments(comment.split_once('\n').map_or("", |(_, rest)| rest));
    }

    sql.strip_prefix("/*").map_or(sql, |comment| after_comments(after_block(comment)))
}

/// What follows the end of a comment, which can hold others.
fn after_block(comment: &str) -> &str {
    let (inside, rest) = comment.split_once("*/").unwrap_or_default();
    let nested = comment.split_once("/*").filter(|(before, _)| before.len() < inside.len());

    nested.map_or(rest, |(_, inner)| after_block(after_block(inner)))
}

#[cfg(test)]
mod tests {
    use super::is_concurrent;

    #[test]
    fn finds_what_works_beside_the_queries() {
        for sql in [
            "-- no-transaction\nCREATE INDEX CONCURRENTLY a ON b (c)",
            "/* a /* b */ c */ create unique index/* d */concurrently a ON b (c)",
            "DROP INDEX CONCURRENTLY IF EXISTS a",
            "REINDEX (VERBOSE, CONCURRENTLY) TABLE a",
            "REINDEX (CONCURRENTLY) TABLE a",
            "REINDEX TABLE CONCURRENTLY a",
            "REINDEX (VERBOSE) TABLE CONCURRENTLY a",
        ] {
            assert!(is_concurrent(sql), "{sql}");
        }
    }

    #[test]
    fn reads_no_comment_no_text_and_no_name() {
        for sql in [
            "",
            "-- CREATE INDEX CONCURRENTLY",
            "/* CREATE INDEX CONCURRENTLY",
            "-- CONCURRENTLY\nALTER TABLE a ADD COLUMN b INT",
            "ALTER TABLE a ADD COLUMN b TEXT DEFAULT 'CONCURRENTLY'",
            "CREATE INDEX a ON b (c) WHERE d = 'CONCURRENTLY'",
            "CREATE INDEX /* CONCURRENTLY */ é ON b (c)",
            "REINDEX TABLE \"concurrently\"",
            "REINDEX (CONCURRENTLY FALSE) TABLE a",
            "REINDEX (CONCURRENTLY, CONCURRENTLY FALSE) TABLE a",
            "/* /* */ CREATE INDEX CONCURRENTLY a ON b (c) */ ALTER TABLE b ADD COLUMN d INT",
            "ALTER TABLE a DETACH PARTITION b CONCURRENTLY",
        ] {
            assert!(!is_concurrent(sql), "{sql}");
        }
    }
}
