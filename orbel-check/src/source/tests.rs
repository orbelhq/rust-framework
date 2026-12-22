use std::path::Path;

use super::{check, violations};

/// The violations of a fixture read from `path`, one `line: message` per line.
fn report(path: &str, text: &str) -> String {
    check(path, text)
        .iter()
        .flat_map(|violation| [violation.line.to_string(), format!(": {}\n", violation.message)])
        .collect()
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
fn keeps_the_application_layer_away_from_http_and_the_interface_layer() {
    let expected = include_str!("../../fixtures/application.expected");
    assert_eq!(report("src/users/application.rs", include_str!("../../fixtures/application.rs.txt")), expected);
}

#[test]
fn keeps_the_order_of_the_layers() {
    let layers = include_str!("../../fixtures/layers.rs.txt");
    let infrastructure = "the infrastructure layer uses `application`, which it knows nothing of";

    assert_eq!(
        report("src/users/interface.rs", layers),
        "3: the interface layer uses `infrastructure`, which it knows nothing of\n"
    );
    assert_eq!(report("src/users/domain.rs", layers).lines().count(), 3);
    assert!(report("src/users/infrastructure.rs", layers).starts_with(&format!("1: {infrastructure}\n4: ")));
    assert_eq!(report("src/users.rs", layers), "");
}

#[test]
fn keeps_a_layer_away_from_the_facade_of_its_domain() {
    let expected = include_str!("../../fixtures/facade.expected");
    let text = include_str!("../../fixtures/facade.rs.txt");

    assert_eq!(report("app/src/users/domain.rs", text), expected);
    assert_eq!(report("src/users/domain/email.rs", text), include_str!("../../fixtures/facade-below.expected"));
    assert_eq!(report("src/domain.rs", text), "");
}

#[test]
fn keeps_sql_in_the_infrastructure_layer() {
    let query = "fn count() {\n    sqlx::query(\"SELECT 1\");\n}\n";
    let model = "#[derive(sqlx::FromRow)]\nstruct User {\n    #[sqlx(json)]\n    tags: Vec<String>,\n}\n";

    for layer in ["interface", "application", "domain"] {
        let expected = format!("2: the {layer} layer uses `sqlx`, which it knows nothing of\n");
        assert_eq!(report(&format!("src/users/{layer}.rs"), query), expected);
    }

    assert_eq!(report("src/users/infrastructure.rs", query), "");
    assert_eq!(report("src/users/domain.rs", model), "");
}

#[test]
fn keeps_what_is_of_http_in_the_core_in_the_interface_layer() {
    let text =
        "use orbel::{Page, Problem};\nuse crate::reports::Problem as Report;\n\nfn check() -> orbel::Result<()> {}\n";

    for layer in ["application", "domain", "infrastructure"] {
        let expected = format!(
            "1: the {layer} layer uses `orbel::Problem`, which is of HTTP\n\
             4: the {layer} layer uses `orbel::Result`, which is of HTTP\n"
        );
        assert_eq!(report(&format!("src/users/{layer}.rs"), text), expected);
    }

    assert_eq!(report("src/users/interface.rs", text), "");
}

#[test]
fn lets_the_interface_layer_use_http() {
    assert_eq!(report("src/users/interface.rs", include_str!("../../fixtures/application.rs.txt")), "");
}

#[test]
fn limits_the_parameters_of_a_constructor() {
    let expected = include_str!("../../fixtures/constructors.expected");
    assert_eq!(report("src/point.rs", include_str!("../../fixtures/constructors.rs.txt")), expected);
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
    let found = violations(Path::new("."), "missing.rs");
    assert_eq!(found.len(), 1);
    assert!(found.iter().all(|violation| violation.message.starts_with("cannot be read: ")));
}
