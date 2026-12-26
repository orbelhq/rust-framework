use std::path::Path;
use std::{fs, io};

use super::{check, violations};
use crate::place::Place;
use crate::project::Project;

/// The violations of a fixture read from `path`, one `line: message` per line.
fn report(path: &str, text: &str) -> String {
    report_at(path, None, text)
}

pub(super) fn report_at(path: &str, place: Option<Place<'_>>, text: &str) -> String {
    check(path, place, text)
        .iter()
        .flat_map(|violation| [violation.line.to_string(), format!(": {}\n", violation.message)])
        .collect()
}

/// Writes a file of a project, and its folder.
pub(super) fn write(file: &Path, text: &str) -> io::Result<()> {
    file.parent().map_or(Ok(()), fs::create_dir_all)?;

    fs::write(file, text)
}

#[test]
fn accepts_a_file_that_keeps_every_rule() {
    assert_eq!(report("src/clean.rs", include_str!("../../fixtures/clean.rs.txt")), "");
}

#[test]
fn measures_complexity_statements_lines_and_nesting() {
    let expected = include_str!("../../fixtures/limits.expected");
    assert_eq!(report("src/limits.rs", include_str!("../../fixtures/limits.rs.txt")), expected);
}

#[test]
fn refuses_vague_names_that_the_file_chooses() {
    let expected = include_str!("../../fixtures/names.expected");
    assert_eq!(report("src/names.rs", include_str!("../../fixtures/names.rs.txt")), expected);
}

#[test]
fn refuses_attributes_and_macros_that_hide_code_from_the_rules() {
    let expected = include_str!("../../fixtures/attributes.expected");
    assert_eq!(report("tests/attributes.rs", include_str!("../../fixtures/attributes.rs.txt")), expected);
}

#[test]
fn reads_the_rules_of_a_macro_as_functions() {
    let expected = include_str!("../../fixtures/macros.expected");
    assert_eq!(report("src/macros.rs", include_str!("../../fixtures/macros.rs.txt")), expected);
}

#[test]
fn refuses_the_vague_name_of_a_target() {
    let expected = "1: the file `utils` uses the vague word `utils`: name the role\n";

    assert_eq!(report("tests/utils.rs", ""), expected);
}

#[test]
fn keeps_modules_private_below_the_crate_root() {
    let expected = include_str!("../../fixtures/modules.expected");
    assert_eq!(report("src/users.rs", include_str!("../../fixtures/modules.rs.txt")), expected);
}

#[test]
fn lets_a_crate_root_publish_its_modules() {
    let expected = include_str!("../../fixtures/modules-root.expected");
    assert_eq!(report("src/lib.rs", include_str!("../../fixtures/modules.rs.txt")), expected);
}

#[test]
fn limits_the_parameters_of_a_function() {
    let expected = include_str!("../../fixtures/parameters.expected");
    assert_eq!(report("src/point.rs", include_str!("../../fixtures/parameters.rs.txt")), expected);
}

#[test]
fn counts_no_line_of_a_function_that_only_lists_routes() {
    let expected = include_str!("../../fixtures/lists.expected");
    assert_eq!(report("src/users/routes.rs", include_str!("../../fixtures/lists.rs.txt")), expected);
}

#[test]
fn limits_the_length_of_a_file_and_of_its_lines() {
    let text = format!("// {}\n{}", "x".repeat(118), "\n".repeat(300));
    let expected =
        "1: the line is over the limit of 120 characters\n301: 301 lines is over the limit of 300 lines of a file\n";
    assert_eq!(report("src/long.rs", &text), expected);
}

#[test]
fn reports_a_file_that_does_not_parse() {
    assert_eq!(report("src/broken.rs", "fn broken( {}"), "1: does not parse: cannot parse string into token stream\n");
}

#[test]
fn reports_a_file_that_cannot_be_read() {
    let found = violations(Path::new("."), &Project::default(), "missing.rs");
    assert_eq!(found.len(), 1);
    assert!(found.iter().all(|violation| violation.message.starts_with("cannot be read: ")));
}
