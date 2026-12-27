use std::env;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

/// What changes the result of a check from outside the repository, with the flags of the compiler: the settings of
/// clippy, and the repository of the hook that git runs, which is not always that of the folder.
const OTHERS: [&str; 5] = ["CLIPPY_ARGS", "CLIPPY_CONF_DIR", "GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE"];

/// A command run in `folder`, without the variables of the shell that would change its result.
pub(crate) fn command(program: &str, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(folder);
    env::vars_os()
        .filter(|(name, _)| is_removed(name))
        .fold(&mut command, |command, (name, _)| command.env_remove(name));

    command
}

/// Whether the variable changes the result, such as `RUSTFLAGS` or `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS`,
/// which can silence a lint.
fn is_removed(name: &OsStr) -> bool {
    let name = name.to_string_lossy();

    name.ends_with("RUSTFLAGS") || name.ends_with("RUSTDOCFLAGS") || OTHERS.contains(&name.as_ref())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::is_removed;

    #[test]
    fn removes_what_would_change_the_result() {
        let flags = ["RUSTFLAGS", "CARGO_ENCODED_RUSTDOCFLAGS", "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS"];
        let removed = [flags.as_slice(), &["CLIPPY_CONF_DIR", "GIT_DIR"]].concat();

        assert!(removed.iter().all(|name| is_removed(OsStr::new(name))));
        assert!(!["PATH", "CARGO_HOME", "GIT_SSH", "RUSTC_WRAPPER"].iter().any(|name| is_removed(OsStr::new(name))));
    }
}
