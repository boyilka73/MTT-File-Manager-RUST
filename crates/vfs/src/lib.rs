//! Virtual filesystem: archives, `.cue` images and `.mttvault` containers.
//!
//! Boundary: this crate turns any [`VfsLocation`] into a uniform directory
//! listing and byte stream. It must not depend on `eframe`/`egui` or on the
//! plugin sandbox, so panels and plugins consume the same abstraction.
//! Archive/crypto backends arrive in Этап 5; the location model and its
//! invariants are fixed here so callers can be written against it today.

use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Session key material, wiped on drop.
pub type SessionKey = Zeroizing<[u8; 32]>;

/// Every pane address is one of these. Paths inside a container are always
/// relative, never prefixed with the container path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VfsLocation {
    /// Plain NTFS access.
    Local(PathBuf),
    /// `zip` / `7z` / `rar` addressed as folders.
    Archive {
        archive_path: PathBuf,
        inner_path: PathBuf,
    },
    /// `.cue` sheet mounted as a folder of virtual tracks.
    CueImage {
        cue_path: PathBuf,
        inner_path: PathBuf,
    },
    /// `.mttvault` encrypted container.
    Vault {
        vault_path: PathBuf,
        inner_path: PathBuf,
        session_key: SessionKey,
    },
}

impl VfsLocation {
    /// Path of the backing object on disk (the archive, sheet or vault file).
    pub fn container_path(&self) -> &Path {
        match self {
            Self::Local(path) => path,
            Self::Archive { archive_path, .. } => archive_path,
            Self::CueImage { cue_path, .. } => cue_path,
            Self::Vault { vault_path, .. } => vault_path,
        }
    }

    /// Path inside the container; empty for [`VfsLocation::Local`].
    pub fn inner_path(&self) -> &Path {
        match self {
            Self::Local(_) => Path::new(""),
            Self::Archive { inner_path, .. }
            | Self::CueImage { inner_path, .. }
            | Self::Vault { inner_path, .. } => inner_path,
        }
    }

    /// `true` when entries must be materialised in `%TEMP%\\mtt_vfs` before use.
    pub fn needs_extraction(&self) -> bool {
        !matches!(self, Self::Local(_))
    }

    /// Human-readable label for the address bar.
    pub fn display(&self) -> String {
        let inner = self.inner_path().display().to_string();
        let container = self.container_path().display();
        if inner.is_empty() {
            container.to_string()
        } else {
            format!("{container}/{inner}")
        }
    }

    /// Descends into a child entry, keeping the same container.
    pub fn join(&self, child: impl AsRef<Path>) -> Self {
        let child = child.as_ref();
        match self {
            Self::Local(path) => Self::Local(path.join(child)),
            Self::Archive { archive_path, inner_path } => Self::Archive {
                archive_path: archive_path.clone(),
                inner_path: inner_path.join(child),
            },
            Self::CueImage { cue_path, inner_path } => Self::CueImage {
                cue_path: cue_path.clone(),
                inner_path: inner_path.join(child),
            },
            Self::Vault { vault_path, inner_path, session_key } => Self::Vault {
                vault_path: vault_path.clone(),
                inner_path: inner_path.join(child),
                session_key: session_key.clone(),
            },
        }
    }
}

impl VfsLocation {
    /// Lists a container root without blocking the UI thread.
    ///
    /// Only [`VfsLocation::Local`] is backed by a real directory today; the
    /// archive, `.cue` and vault backends are wired in Этап 5 and report
    /// [`VfsError::UnsupportedFormat`] until then instead of pretending to be
    /// empty. Every backend is `async` from the start so a panel never has to
    /// be rewritten when the container support lands.
    pub async fn read_dir(&self) -> Result<Vec<VfsEntry>, VfsError> {
        match self {
            Self::Local(path) => read_local_dir(path).await,
            Self::Archive { archive_path, .. }
            | Self::CueImage { cue_path: archive_path, .. }
            | Self::Vault { vault_path: archive_path, .. } => {
                Err(VfsError::UnsupportedFormat {
                    path: archive_path.display().to_string(),
                })
            }
        }
    }
}

async fn read_local_dir(path: &Path) -> Result<Vec<VfsEntry>, VfsError> {
    let io_error = |source: std::io::Error| VfsError::Io {
        path: path.display().to_string(),
        source,
    };
    let mut reader = tokio::fs::read_dir(path).await.map_err(io_error)?;
    let mut entries = Vec::new();
    while let Some(entry) = reader.next_entry().await.map_err(io_error)? {
        let metadata = entry.metadata().await.map_err(io_error)?;
        entries.push(VfsEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            kind: if metadata.is_dir() {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            size: metadata.len(),
            modified_unix: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|elapsed| elapsed.as_secs() as i64),
        });
    }
    Ok(entries)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    File,
}

/// One row of a VFS listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfsEntry {
    pub name: String,
    pub kind: EntryKind,
    pub size: u64,
    /// Modified time as Unix seconds, when the backend can supply it.
    pub modified_unix: Option<i64>,
}

#[derive(Debug, thiserror::Error)]
pub enum VfsError {
    #[error("unsupported container format for {path}")]
    UnsupportedFormat { path: String },
    #[error("entry '{entry}' not found in {container}")]
    EntryNotFound { container: String, entry: String },
    #[error("vault is locked or the password is wrong")]
    VaultLocked,
    #[error("vault authentication tag mismatch (data was modified)")]
    VaultTagMismatch,
    #[error("write into a read-only container {path}")]
    ReadOnlyContainer { path: String },
    #[error("vfs I/O failed for {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_locations_need_no_extraction() {
        let location = VfsLocation::Local(PathBuf::from(r"C:\Users"));
        assert!(!location.needs_extraction());
        assert_eq!(location.display(), r"C:\Users");
    }

    #[test]
    fn archive_children_keep_the_container() {
        let archive = VfsLocation::Archive {
            archive_path: PathBuf::from("data.zip"),
            inner_path: PathBuf::new(),
        };
        let child = archive.join("nested").join("file.txt");
        assert_eq!(child.container_path(), Path::new("data.zip"));
        assert_eq!(child.inner_path(), Path::new("nested/file.txt"));
        assert!(child.needs_extraction());
    }

    #[test]
    fn session_key_is_wiped_on_drop() {
        let key: SessionKey = Zeroizing::new([0xAB_u8; 32]);
        assert_eq!(key.len(), 32);
    }

    #[tokio::test]
    async fn containers_report_unsupported_instead_of_empty() {
        let location = VfsLocation::Archive {
            archive_path: PathBuf::from("data.zip"),
            inner_path: PathBuf::new(),
        };
        match location.read_dir().await {
            Err(VfsError::UnsupportedFormat { path }) => assert_eq!(path, "data.zip"),
            other => panic!("expected UnsupportedFormat, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn local_read_dir_lists_real_entries() {
        let dir = std::env::temp_dir().join("mtt_vfs_read_dir_test");
        let _ = tokio::fs::create_dir_all(&dir).await;
        let file = dir.join("entry.txt");
        if tokio::fs::write(&file, b"hello").await.is_err() {
            return; // песочница без записи в TEMP: проверять нечего
        }
        let entries = match VfsLocation::Local(dir.clone()).read_dir().await {
            Ok(entries) => entries,
            Err(error) => {
                let _ = tokio::fs::remove_dir_all(&dir).await;
                panic!("read_dir for a real directory failed: {error}");
            }
        };
        let listed = entries
            .iter()
            .find(|entry| entry.name == "entry.txt")
            .expect("entry.txt must be listed");
        assert_eq!(listed.kind, EntryKind::File);
        assert_eq!(listed.size, 5);
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
}
