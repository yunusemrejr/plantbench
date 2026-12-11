//! Check the full set of destinations before writing the first result.
//! Includes hard links and different spellings of a path that doesn't exist yet.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

fn key(path: &Path) -> Result<PathBuf, String> {
    let error = |e| format!("cannot inspect output {}: {e}", path.display());
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => Err(format!(
            "output must be a regular file, not a directory, link or device: {}",
            path.display()
        )),
        Ok(_) => path.canonicalize().map_err(error),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let name = path.file_name().ok_or_else(|| error(e))?;
            let dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let parent = dir.canonicalize().map_err(error)?;
            if !parent.is_dir() {
                return Err(format!("expected a directory: {}", dir.display()));
            }
            Ok(parent.join(name))
        }
        Err(e) => Err(error(e)),
    }
}

/// Reject collisions between inputs and outputs or between two outputs.
/// Input paths must exist. Use `create_new` at write time for files that
/// must never replace another file. This preflight cannot prevent a race.
pub fn check_paths(inputs: &[&Path], outputs: &[&Path]) -> Result<(), String> {
    let mut checked: Vec<(PathBuf, &Path, bool)> = Vec::new();
    for &out in outputs {
        let dest = key(out)?;
        let exists = out
            .try_exists()
            .map_err(|e| format!("{}: {e}", out.display()))?;
        let same = |other: &Path| {
            same_file::is_same_file(out, other).map_err(|e| {
                format!(
                    "cannot compare {} and {}: {e}",
                    out.display(),
                    other.display()
                )
            })
        };
        if exists {
            for input in inputs {
                if same(input)? {
                    return Err(format!(
                        "output would overwrite the input file: {}",
                        input.display()
                    ));
                }
            }
        }
        for (previous, path, other_exists) in &checked {
            let mut equal = dest == *previous;
            if cfg!(any(windows, target_os = "macos")) {
                equal |= dest
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&previous.to_string_lossy());
            }
            if equal || (exists && *other_exists && same(path)?) {
                return Err(format!(
                    "outputs must be different files: {}",
                    out.display()
                ));
            }
        }
        checked.push((dest, out, exists));
    }
    Ok(())
}

/// Write a deterministic demo. Reuse a byte-identical sample, refuse an
/// edited file, and never truncate an existing path (including symlinks).
pub fn write_sample(path: &Path, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    use std::io::{self, Write};
    let bytes = bytes.as_ref();
    match fs::File::create_new(path) {
        Ok(mut file) => {
            if let Err(error) = file.write_all(bytes).and_then(|()| file.flush()) {
                drop(file);
                let _ = fs::remove_file(path);
                return Err(error);
            }
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(path)?;
            if meta.is_file() && meta.len() == bytes.len() as u64 && fs::read(path)? == bytes {
                Ok(())
            } else {
                Err(io::Error::new(ErrorKind::AlreadyExists,
                    format!("{} already exists and differs from the demo. Choose an empty folder or move the file first.", path.display())))
            }
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_aliases_before_creating_any_outputs() {
        let dir = std::env::temp_dir().join(format!("plantbench-paths-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file.csv");
        let alias = dir.join("second.csv");
        let new = dir.join("new.csv");
        fs::write(&file, "data").unwrap();
        fs::hard_link(&file, &alias).unwrap();
        assert!(check_paths(&[&file], &[&file]).is_err());
        assert!(check_paths(&[&file], &[&new, &alias]).is_err());
        assert!(check_paths(&[], &[&file, &alias]).is_err());
        assert!(check_paths(&[], &[&new, &dir.join("./new.csv")]).is_err());
        assert!(check_paths(&[&file], &[&dir]).is_err());
        check_paths(&[&file], &[&new]).unwrap();
        check_paths(&[], &[&new, &file]).unwrap();
        assert!(!new.exists());
        write_sample(&new, "demo").unwrap();
        write_sample(&new, "demo").unwrap();
        assert_eq!(
            write_sample(&new, "modified").unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&new).unwrap(), b"demo");
        fs::remove_dir_all(dir).unwrap();
    }
}
