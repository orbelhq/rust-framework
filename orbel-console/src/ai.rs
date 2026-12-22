use std::path::{Path, PathBuf};
use std::{fs, io};

use serde_json::json;
use walkdir::WalkDir;

use crate::output::{Failure, Output};

const SOURCE: &str = ".ai/skills";

/// Where the AI agents read the skills of a project.
const TARGETS: [&str; 2] = [".claude/skills", ".agents/skills"];

/// Copies every file of the skills to each target, in the place of the older copies.
pub(crate) fn install(folder: &Path) -> Result<Output, Failure> {
    let skills = skills(&folder.join(SOURCE))?;
    let copies = TARGETS.iter().map(|target| copy(folder, &skills, target)).collect::<Result<Vec<_>, _>>()?;
    let files = copies.concat();
    let text = format!("Installed {} skill files in {}.", files.len(), TARGETS.join(" and "));

    Ok(Output { json: json!({ "files": files }), text })
}

/// The files of the skills, by their path in the source.
fn skills(source: &Path) -> Result<Vec<PathBuf>, Failure> {
    let entries = WalkDir::new(source).sort_by_file_name().into_iter().collect::<Result<Vec<_>, _>>()?;
    let files = entries.iter().filter(|entry| entry.file_type().is_file());

    Ok(files.filter_map(|entry| entry.path().strip_prefix(source).ok()).map(Path::to_path_buf).collect())
}

/// Copies the skills to a target; their paths there.
fn copy(folder: &Path, skills: &[PathBuf], target: &str) -> io::Result<Vec<PathBuf>> {
    let copies: Vec<PathBuf> = skills.iter().map(|skill| Path::new(target).join(skill)).collect();

    for (skill, copy) in skills.iter().zip(&copies) {
        let copy = folder.join(copy);
        fs::create_dir_all(copy.parent().unwrap_or(folder))?;
        fs::copy(folder.join(SOURCE).join(skill), copy)?;
    }

    Ok(copies)
}
