//! Files that a program ships with its executable.

use std::path::Path;

/// Where a relative `path` is: beside the executable, or else relative to the working directory.
pub fn resolve(path: &str) -> String {
    resolve_in(None, path)
}

/// As [`resolve`], but the `resources` directory of an app bundle comes first.
pub fn resolve_in(resources: Option<&Path>, path: &str) -> String {
    let exe = std::env::current_exe().ok();
    first_in([resources, exe.as_deref().and_then(Path::parent)], path)
}

/// `path` in the first of `dirs` that has it, or else unchanged. An absolute path is unchanged too.
fn first_in<const N: usize>(dirs: [Option<&Path>; N], path: &str) -> String {
    if path.is_empty() || Path::new(path).is_absolute() {
        return path.to_string();
    }
    dirs.into_iter()
        .flatten()
        .map(|dir| dir.join(path))
        .find(|file| file.exists())
        .map_or_else(
            || path.to_string(),
            |file| file.to_string_lossy().into_owned(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_path_is_looked_up_in_order() {
        let root = std::env::temp_dir().join(format!("perry-ui-assets-{}", std::process::id()));
        let (first, second) = (root.join("first"), root.join("second"));
        for dir in [&first, &second] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("both.png"), "").unwrap();
        }
        std::fs::write(second.join("one.png"), "").unwrap();
        let dirs = [None, Some(first.as_path()), Some(second.as_path())];
        let found = |dir: &Path, name| dir.join(name).to_string_lossy().into_owned();

        assert_eq!(first_in(dirs, "both.png"), found(&first, "both.png"));
        assert_eq!(first_in(dirs, "one.png"), found(&second, "one.png"));
        for unchanged in ["none.png", "", "/both.png"] {
            assert_eq!(first_in(dirs, unchanged), unchanged);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_directory_of_the_executable_is_searched() {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        assert_eq!(resolve(name), exe.to_string_lossy());
    }
}
