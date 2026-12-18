use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const ROOT_DEFAULT: &str = "/sys";

#[derive(Clone, Debug)]
pub struct Fs { root: PathBuf }

impl Fs {
    pub fn new(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = root.as_ref();
        if root.as_os_str().is_empty() { return Err(io::Error::new(io::ErrorKind::InvalidInput, "probe: empty root")); }
        Ok(Self { root: root.to_path_buf() })
    }
    pub fn root(&self) -> &Path { &self.root }
    pub(crate) fn path(&self, relative: &str) -> PathBuf { self.root.join(relative) }
    pub(crate) fn read_string(&self, relative: &str) -> io::Result<Option<String>> {
        match fs::read(self.path(relative)) {
            Ok(data) => Ok(Some(String::from_utf8_lossy(&data).trim_end_matches('\n').to_owned())),
            Err(e) if e.kind() == io::ErrorKind::NotFound || e.kind() == io::ErrorKind::PermissionDenied => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub(crate) fn read_int(&self, relative: &str) -> io::Result<Option<i64>> {
        let Some(value) = self.read_string(relative)? else { return Ok(None); };
        Ok(value.trim().parse::<i64>().ok())
    }
    pub(crate) fn read_bytes(&self, relative: &str) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.path(relative)) {
            Ok(data) => Ok(Some(data)),
            Err(e) if e.kind() == io::ErrorKind::NotFound || e.kind() == io::ErrorKind::PermissionDenied => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub(crate) fn read_link(&self, relative: &str) -> io::Result<String> {
        match fs::read_link(self.path(relative)) {
            Ok(target) => Ok(target.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_owned()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(e),
        }
    }
    pub(crate) fn exists(&self, relative: &str) -> bool { fs::symlink_metadata(self.path(relative)).is_ok() }
    pub(crate) fn entries(&self, relative: &str) -> io::Result<Vec<String>> {
        let entries = match fs::read_dir(self.path(relative)) {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::NotFound || e.kind() == io::ErrorKind::PermissionDenied => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut names = entries.filter_map(Result::ok).filter_map(|e| e.file_name().into_string().ok()).collect::<Vec<_>>();
        names.sort();
        Ok(names)
    }
}
