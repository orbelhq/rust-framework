use std::path::PathBuf;
use std::{fs, io};

use super::tests::{report_at, write};
use crate::place::Place;
use crate::project::Project;
use crate::scratch;

const MANIFEST: &str = "[dependencies]\norbel = \"0.1\"\nserde-json = \"1\"\naxum = \"0.8\"\nsqlx = \"0.9\"\n\
    thiserror = \"2\"\ntokio = \"1\"\n";

/// A project with a flat domain, `users`, and one in layers, `orders`.
fn project(name: &str) -> io::Result<PathBuf> {
    let root = scratch::folder(name)?;
    fs::write(root.join("Cargo.toml"), MANIFEST)?;

    for (module, file) in [("users", "routes.rs"), ("orders", "module.rs"), ("bootstrap", "app.rs")] {
        let folder = root.join("src").join(module);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join(file), "")?;
    }

    Ok(root)
}

/// The violations of a fixture in this file of the project.
fn report_in(file: &str, text: &str) -> io::Result<String> {
    let root = project(&file.replace('/', "-"))?;

    write(&root.join(file), text)?;
    let project = Project::of(&root, &[file.to_owned()]);

    Ok(report_at(file, Place::of(&project, file), text))
}

#[test]
fn keeps_each_file_of_a_domain_to_its_role() -> io::Result<()> {
    let uses = include_str!("../../fixtures/roles.rs.txt");

    assert_eq!(report_in("src/users/handlers.rs", uses)?, include_str!("../../fixtures/roles-handlers.expected"));
    assert_eq!(report_in("src/users/service.rs", uses)?, include_str!("../../fixtures/roles-service.expected"));
    assert_eq!(report_in("src/users/user.rs", uses)?, include_str!("../../fixtures/roles-model.expected"));
    assert_eq!(report_in("src/reports/totals.rs", uses)?, "");
    assert_eq!(report_in("tests/users/service.rs", uses)?, "");
    Ok(())
}

#[test]
fn keeps_the_handlers_and_the_response_inside_their_domain() -> io::Result<()> {
    let expected = include_str!("../../fixtures/domain.expected");

    assert_eq!(report_in("src/users.rs", include_str!("../../fixtures/domain.rs.txt"))?, expected);
    Ok(())
}

/// A path made of the names that a macro takes would pass the role.
#[test]
fn keeps_the_macros_out_of_the_domains() -> io::Result<()> {
    let text = "macro_rules! table {\n    ($name:ident) => { $name::Table };\n}\n";

    assert_eq!(
        report_in("src/users/handlers.rs", text)?,
        "1: `macro_rules!` is refused: the strict rules cannot read what it holds\n"
    );
    assert_eq!(report_at("src/names.rs", None, text), "");
    Ok(())
}

#[test]
fn keeps_each_layer_to_its_role() -> io::Result<()> {
    let uses = include_str!("../../fixtures/layers.rs.txt");
    let layers = [
        ("src/orders/domain.rs", include_str!("../../fixtures/layers-domain.expected")),
        ("src/orders/domain/order.rs", include_str!("../../fixtures/layers-domain.expected")),
        ("src/orders/application/pay.rs", include_str!("../../fixtures/layers-application.expected")),
        ("src/orders/infrastructure/orders.rs", include_str!("../../fixtures/layers-infrastructure.expected")),
        ("src/orders/interfaces/handlers.rs", include_str!("../../fixtures/layers-interfaces.expected")),
        ("src/orders/module.rs", include_str!("../../fixtures/layers-module.expected")),
    ];

    for (file, expected) in layers {
        assert_eq!(report_in(file, uses)?, expected, "{file}");
    }

    Ok(())
}

#[test]
fn refuses_the_former_folder_of_the_layer_interfaces() -> io::Result<()> {
    let renamed = "1: the folder `http` of a domain is its layer `interfaces`: rename it to `interfaces`\n";

    assert_eq!(report_in("src/orders/http/routes.rs", "")?, renamed);
    assert_eq!(report_in("src/orders/http.rs", "")?, renamed);
    assert_eq!(report_in("src/orders/infrastructure/http.rs", "")?, "");
    assert_eq!(report_in("src/users/http.rs", "")?, "");
    assert_eq!(report_in("src/reports/http.rs", "")?, "");
    assert_eq!(report_in("src/bootstrap/http.rs", "")?, "");
    Ok(())
}

#[test]
fn keeps_the_start_of_the_api_out_of_the_domains() -> io::Result<()> {
    let uses = include_str!("../../fixtures/bootstrap.rs.txt");
    let started = include_str!("../../fixtures/bootstrap-start.expected");
    let middleware = include_str!("../../fixtures/bootstrap-middleware.expected");

    assert_eq!(report_in("src/bootstrap/app.rs", uses)?, include_str!("../../fixtures/bootstrap-settings.expected"));
    assert_eq!(report_in("src/database/seeds/users.rs", uses)?, started);
    assert_eq!(report_in("src/bootstrap/middleware/audit.rs", uses)?, middleware);
    assert_eq!(report_in("src/bootstrap.rs", uses)?, started);
    assert_eq!(report_in("src/main.rs", uses)?, started);
    Ok(())
}

/// `self::super` is another way to write `super`.
#[test]
fn reads_a_path_whatever_its_first_names() -> io::Result<()> {
    let refused = "`infrastructure` is not for the layer application";
    let uses = "use self::super::infrastructure::Orders;\nuse self::pay::Pay;\nuse super::infrastructure::Row;\n";

    assert_eq!(report_in("src/orders/application.rs", uses)?, format!("1: {refused}\n3: {refused}\n"));
    Ok(())
}
