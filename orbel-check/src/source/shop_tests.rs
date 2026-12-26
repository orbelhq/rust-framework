use std::collections::BTreeMap;
use std::io;

use super::tests::write;
use super::violations;
use crate::project::Project;
use crate::scratch;

/// The files of a project, each after a line `//@ ` with its path. A line to refuse ends with `// want: ` and a part of
/// the message.
const SHOP: [&str; 3] = [
    include_str!("../../fixtures/shop/shared.rs.txt"),
    include_str!("../../fixtures/shop/flat.rs.txt"),
    include_str!("../../fixtures/shop/layers.rs.txt"),
];
const MANIFEST: &str = "[package]\nname = \"app\"\n\n[dependencies]\norbel = \"1\"\nrusqlite = \"0.37\"\n\
    sessions-store = \"1\"\nsqlx = \"0.9\"\n\n\
    [target.'cfg(unix)'.dependencies]\ndatabase = { package = \"sqlx\", version = \"0.9\" }\n";
const LOCK: &str = "[[package]]\nname = \"orbel\"\ndependencies = [\"sqlx\"]\n\n\
    [[package]]\nname = \"sessions-store\"\ndependencies = [\"pooled 0.2.0\"]\n\n\
    [[package]]\nname = \"pooled\"\ndependencies = [\"tokio-postgres\"]\n\n\
    [[package]]\nname = \"plain-text\"\ndependencies = [\"serde\"]\n";

/// The part of the message that each line to refuse is to have, by its file and its number.
fn wanted(file: &str, text: &str) -> BTreeMap<String, String> {
    let lines = text.lines().enumerate().filter_map(|(index, line)| Some((index, line.split_once("// want: ")?.1)));

    lines.map(|(index, part)| (format!("{file}:{:03}", index + 1), part.to_owned())).collect()
}

/// The violations of a project of these files, together for each line.
fn found(files: &[(&str, &str)]) -> io::Result<BTreeMap<String, String>> {
    let root = scratch::folder("shop")?;

    for (file, text) in [("Cargo.toml", MANIFEST), ("Cargo.lock", LOCK)].iter().chain(files) {
        write(&root.join(file), text)?;
    }

    let names: Vec<String> = files.iter().map(|(file, _)| (*file).to_owned()).collect();
    let project = Project::of(&root, &names);
    let mut found: BTreeMap<String, String> = BTreeMap::new();

    for violation in names.iter().flat_map(|file| violations(&root, &project, file)) {
        found.entry(format!("{}:{:03}", violation.path, violation.line)).or_default().push_str(&violation.message);
    }

    Ok(found)
}

#[test]
fn keeps_the_tables_behind_the_service_whatever_leads_to_them() -> io::Result<()> {
    let parts = SHOP.iter().flat_map(|part| part.split("//@ ").skip(1));
    let files: Vec<(&str, &str)> = parts.filter_map(|file| file.split_once('\n')).collect();
    let wanted: BTreeMap<String, String> = files.iter().flat_map(|(file, text)| wanted(file, text)).collect();
    let mut found = found(&files)?;
    let missed: Vec<(&String, &String)> =
        wanted.iter().filter(|(line, part)| !found.get(*line).is_some_and(|message| message.contains(*part))).collect();

    assert_eq!(missed, Vec::new(), "{found:#?}");
    found.retain(|line, _| !wanted.contains_key(line));
    assert_eq!(found, BTreeMap::new());
    Ok(())
}
