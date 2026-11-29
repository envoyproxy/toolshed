use super::{Failure, Outcome};
use crate::duration;
use serde::Deserialize;
use std::fmt;
use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::FileTypeExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

#[derive(Debug, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum FileType {
    File,
    Dir,
    Socket,
    Fifo,
    Symlink,
}

/// A path that exists (or, with `exists: false`, does not).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub path: PathBuf,
    #[serde(default = "yes")]
    pub exists: bool,
    #[serde(rename = "type")]
    pub file_type: Option<FileType>,
    #[serde(default)]
    pub non_empty: bool,
    /// Fail when the file was last modified longer ago than this.
    #[serde(default, with = "duration::option")]
    pub max_age: Option<Duration>,
}

fn yes() -> bool {
    true
}

impl File {
    pub fn validate(&self) -> Result<(), String> {
        super::absolute(&self.path, "file: path")?;
        if self.max_age.is_some_and(|age| age.is_zero()) {
            return Err("file: max_age must be more than 0".to_string());
        }
        if !self.exists && (self.file_type.is_some() || self.non_empty || self.max_age.is_some()) {
            return Err("file: exists: false cannot be combined with other conditions".to_string());
        }
        // Only of a regular file can it be told.
        if self.non_empty && !matches!(self.file_type, None | Some(FileType::File)) {
            return Err("file: non_empty is only for type: file".to_string());
        }
        // A path that ends so is one through a directory, and anything
        // else there would be taken for nothing.
        let through = self.path.as_os_str().as_encoded_bytes().ends_with(b"/");
        if through && self.path.parent().is_some() && self.file_type != Some(FileType::Dir) {
            return Err("file: a path ending in / is only for type: dir".to_string());
        }
        Ok(())
    }

    pub fn run(&self) -> Outcome {
        // Symlinks are followed unless a symlink is what is being asked
        // for, or nothing at all is: one that leads nowhere is still there.
        let meta = if self.file_type == Some(FileType::Symlink) || !self.exists {
            fs::symlink_metadata(&self.path)
        } else {
            fs::metadata(&self.path)
        };
        let meta = match meta {
            Ok(meta) if self.exists => meta,
            Ok(_) => return Err(Failure::no("exists")),
            // A path through something that is not a directory is as absent
            // as one that is simply not there.
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                return if self.exists {
                    Err(Failure::no("not found"))
                } else {
                    Ok(())
                };
            }
            // Not allowed to look, for one, says nothing either way.
            Err(e) => return Err(e.to_string().into()),
        };
        if let Some(wanted) = self.file_type {
            let kind = meta.file_type();
            let matched = match wanted {
                FileType::File => kind.is_file(),
                FileType::Dir => kind.is_dir(),
                FileType::Socket => kind.is_socket(),
                FileType::Fifo => kind.is_fifo(),
                FileType::Symlink => kind.is_symlink(),
            };
            if !matched {
                return Err(Failure::no(format!("not a {wanted:?}").to_lowercase()));
            }
        }
        if self.non_empty {
            if !meta.is_file() {
                return Err("non_empty can only be told of a regular file".into());
            }
            // Some files (those of /proc, for one) have no size to speak
            // of, and are only found empty by reading them.
            if meta.len() == 0 {
                let mut byte = [0u8; 1];
                let read = fs::File::open(&self.path)
                    .and_then(|mut file| file.read(&mut byte))
                    .map_err(|e| e.to_string())?;
                if read == 0 {
                    return Err(Failure::no("empty"));
                }
            }
        }
        if let Some(max_age) = self.max_age {
            let modified = meta.modified().map_err(|e| e.to_string())?;
            // A modification time in the future counts as fresh.
            let age = SystemTime::now()
                .duration_since(modified)
                .unwrap_or_default();
            if age > max_age {
                return Err(Failure::no("not modified within max_age"));
            }
        }
        Ok(())
    }
}

impl fmt::Display for File {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "file {}", self.path.display())?;
        if !self.exists {
            write!(f, " absent")?;
        }
        if let Some(kind) = self.file_type {
            write!(f, " type={}", format!("{kind:?}").to_lowercase())?;
        }
        if self.non_empty {
            write!(f, " non_empty")?;
        }
        if let Some(max_age) = self.max_age {
            write!(f, " max_age={max_age:?}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use tempfile::TempDir;

    fn probe(dir: &TempDir, name: &str, extra: &str) -> File {
        let path = dir.path().join(name);
        serde_yaml::from_str(&format!("{{path: {}{extra}}}", path.display())).unwrap()
    }

    #[test]
    fn presence_and_absence() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("here"), "x").unwrap();
        assert_eq!(probe(&dir, "here", "").run(), Ok(()));
        assert!(probe(&dir, "gone", "").run().is_err());
        assert_eq!(probe(&dir, "gone", ", exists: false").run(), Ok(()));
        assert!(probe(&dir, "here", ", exists: false").run().is_err());
    }

    #[test]
    fn a_path_through_a_file_is_absent() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("here"), "x").unwrap();
        assert_eq!(
            probe(&dir, "here/child", "").run(),
            Err(Failure::no("not found"))
        );
        assert_eq!(probe(&dir, "here/child", ", exists: false").run(), Ok(()));
    }

    #[test]
    fn a_link_to_nowhere_is_not_absent() {
        let dir = TempDir::new().unwrap();
        std::os::unix::fs::symlink(dir.path().join("gone"), dir.path().join("link")).unwrap();
        assert_eq!(
            probe(&dir, "link", ", exists: false").run(),
            Err(Failure::no("exists"))
        );
        assert_eq!(probe(&dir, "link", "").run(), Err(Failure::no("not found")));
        let ok: File = serde_yaml::from_str("{path: /x/, type: dir}").unwrap();
        assert!(ok.validate().is_ok());
        let ok: File = serde_yaml::from_str("{path: /x, non_empty: true, type: file}").unwrap();
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn types() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("file"), "x").unwrap();
        fs::create_dir(dir.path().join("dir")).unwrap();
        let _listener = UnixListener::bind(dir.path().join("sock")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("file"), dir.path().join("link")).unwrap();

        assert_eq!(probe(&dir, "file", ", type: file").run(), Ok(()));
        assert_eq!(probe(&dir, "dir", ", type: dir").run(), Ok(()));
        assert_eq!(probe(&dir, "sock", ", type: socket").run(), Ok(()));
        assert_eq!(probe(&dir, "link", ", type: symlink").run(), Ok(()));
        assert_eq!(probe(&dir, "link", ", type: file").run(), Ok(()));
        assert!(probe(&dir, "file", ", type: socket").run().is_err());
        assert!(probe(&dir, "file", ", type: symlink").run().is_err());
        assert!(probe(&dir, "dir", ", type: file").run().is_err());
    }

    #[test]
    fn non_empty_and_max_age() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("empty"), "").unwrap();
        fs::write(dir.path().join("full"), "x").unwrap();
        assert!(probe(&dir, "empty", ", non_empty: true").run().is_err());
        assert_eq!(probe(&dir, "full", ", non_empty: true").run(), Ok(()));
        assert_eq!(probe(&dir, "full", ", max_age: 1m").run(), Ok(()));

        let old = fs::File::options()
            .write(true)
            .open(dir.path().join("full"))
            .unwrap();
        old.set_modified(SystemTime::now() - Duration::from_secs(120))
            .unwrap();
        assert!(probe(&dir, "full", ", max_age: 1m").run().is_err());
        old.set_modified(SystemTime::now() + Duration::from_secs(120))
            .unwrap();
        assert_eq!(probe(&dir, "full", ", max_age: 1m").run(), Ok(()));
    }

    #[test]
    fn non_empty_reads_what_has_no_size() {
        // Files of /proc say they are of no length.
        let version: File = serde_yaml::from_str("{path: /proc/version, non_empty: true}").unwrap();
        assert_eq!(fs::metadata("/proc/version").unwrap().len(), 0);
        assert_eq!(version.run(), Ok(()));
        // It is not a thing that can be said of a directory.
        let dir: File = serde_yaml::from_str("{path: /proc, non_empty: true}").unwrap();
        let failure = dir.run().unwrap_err();
        assert!(!failure.known, "{failure}");
    }

    #[test]
    fn absent_excludes_other_conditions() {
        let dir = TempDir::new().unwrap();
        assert!(
            probe(&dir, "x", ", exists: false, type: file")
                .validate()
                .is_err()
        );
        assert!(probe(&dir, "x", ", exists: false").validate().is_ok());
        for bad in [
            "path: ''",
            "path: relative",
            "path: \"/a\\0b\"",
            "{path: /x, max_age: 0s}",
            "{path: /x, non_empty: true, type: dir}",
            "{path: /x, non_empty: true, type: symlink}",
            "{path: /x/}",
            "{path: /x/, exists: false}",
            "{path: /x/, type: file}",
        ] {
            let probe: File = serde_yaml::from_str(bad).unwrap();
            assert!(probe.validate().is_err(), "{bad}");
        }
    }
}
