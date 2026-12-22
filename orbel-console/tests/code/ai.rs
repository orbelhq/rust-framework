use serde_json::{Value, json};

use crate::project::{Test, orbel, project, read, write};

#[tokio::test]
async fn copies_the_skills_where_the_agents_read_them() -> Test {
    let project = project()?;
    write(&project, ".ai/skills/orbel-data/SKILL.md", "New.\n")?;
    write(&project, ".claude/skills/orbel-data/SKILL.md", "Old.\n")?;
    let installed = orbel(&project, &["ai", "install", "--json"]).await?;
    let files = [".claude/skills/orbel-data/SKILL.md", ".agents/skills/orbel-data/SKILL.md"];

    assert_eq!(serde_json::from_str::<Value>(&installed.output)?, json!({ "files": files }));
    assert_eq!(files.map(|file| read(&project, file).ok()), [Some("New.\n".into()), Some("New.\n".into())]);
    Ok(())
}

#[tokio::test]
async fn needs_skills_to_install() -> Test {
    let failed = orbel(&project()?, &["ai", "install"]).await?;

    assert!(failed.code == 1 && failed.errors.contains(".ai/skills"), "{failed:?}");
    Ok(())
}
