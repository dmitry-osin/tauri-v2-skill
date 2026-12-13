use crate::ResultCode;
#[cfg(unix)]
use std::fs;
use std::fs::{File, Metadata};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const LIMIT: usize = 1024 * 1024;
const BOM: &[u8] = &[0xef, 0xbb, 0xbf];

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Format {
    pub(crate) bom: bool,
    pub(crate) crlf: bool,
}

fn visible(s: &str) -> bool {
    !s.chars().any(|c| c.is_control() || matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}

#[cfg(windows)]
fn local(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(drive)) = path.components().next() else {
        return false;
    };
    if !matches!(drive.kind(), Prefix::Disk(_)) {
        return false;
    }
    path.components().all(|c| match c {
        Component::Normal(name) => {
            let s = name.to_string_lossy();
            let stem = s
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_uppercase();
            let numbered = ["COM", "LPT"].iter().any(|prefix| {
                stem.strip_prefix(*prefix)
                    .is_some_and(|tail| tail.chars().count() == 1 && "0123456789¹²³".contains(tail))
            });
            !s.contains(':')
                && !s.ends_with([' ', '.'])
                && !numbered
                && !matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
        }
        _ => true,
    })
}

pub fn markdown(path: &Path) -> bool {
    if !path.is_absolute() || !path.to_str().is_some_and(visible) {
        return false;
    }
    #[cfg(windows)]
    if !local(path) {
        return false;
    }
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default();
    ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
}

fn safe_leaf(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    meta.file_type().is_file()
}

fn inspect(path: &Path) -> ResultCode<Metadata> {
    let info = path.symlink_metadata().map_err(|_| "missing")?;
    if !safe_leaf(&info) || info.len() > LIMIT as u64 {
        return Err("unsupported_file");
    }
    Ok(info)
}

pub fn raw(path: &Path) -> ResultCode<Vec<u8>> {
    if !markdown(path) {
        return Err("extension");
    }
    inspect(path)?;
    let file = File::open(path).map_err(|_| "read_failed")?;
    if !safe_leaf(&file.metadata().map_err(|_| "read_failed")?) {
        return Err("unsupported_file");
    }
    let mut bytes = Vec::new();
    file.take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "read_failed")?;
    if bytes.len() > LIMIT {
        return Err("too_large");
    }
    Ok(bytes)
}

pub fn decode(bytes: &[u8]) -> ResultCode<(String, Format)> {
    let (text, mut format) = decode_draft(bytes, None)?;
    // Only a new file read is ambiguous. A second marker starts the text.
    if text.starts_with('\u{feff}') {
        format.bom = false;
    }
    Ok((text, format))
}

// A leading U+FEFF can be content even when its UTF-8 bytes look like a signature.
pub fn decode_draft(bytes: &[u8], marker: Option<bool>) -> ResultCode<(String, Format)> {
    let bom = marker.unwrap_or_else(|| bytes.starts_with(BOM));
    let payload = if bom {
        bytes.strip_prefix(BOM).ok_or("recovery_invalid")?
    } else {
        bytes
    };
    let text = std::str::from_utf8(payload).map_err(|_| "encoding")?;
    let crlf = text.contains("\r\n");
    let clean = text.replace("\r\n", "\n");
    if clean.contains(['\r', '\0'])
        || (crlf && clean.matches('\n').count() != text.matches("\r\n").count())
    {
        return Err("encoding");
    }
    Ok((clean, Format { bom, crlf }))
}

impl Format {
    fn external(mut self, text: &str) -> Self {
        self.bom |= text.starts_with('\u{feff}');
        self
    }

    pub fn file_bytes(self, text: &str) -> ResultCode<Vec<u8>> {
        self.external(text).encode(text)
    }

    // Drafts have an explicit BOM column. Compare their payload to the
    // external baseline without allocating a second copy of the document.
    pub fn matches_file(self, text: &str, draft: &[u8], base: &[u8]) -> bool {
        if self.external(text).bom != self.bom {
            return base.strip_prefix(BOM) == Some(draft);
        }
        base == draft
    }

    pub fn encode(self, text: &str) -> ResultCode<Vec<u8>> {
        if text.len() > LIMIT {
            return Err("too_large");
        }
        if text.contains(['\0', '\r']) {
            return Err("encoding");
        }
        let mut bytes = Vec::new();
        if self.bom {
            bytes.extend_from_slice(BOM);
        }
        if self.crlf {
            bytes.extend_from_slice(text.replace('\n', "\r\n").as_bytes());
        } else {
            bytes.extend_from_slice(text.as_bytes());
        }
        if bytes.len() > LIMIT {
            return Err("too_large");
        }
        Ok(bytes)
    }
}

fn check_target(path: &Path, baseline: &[u8]) -> ResultCode<Metadata> {
    let info = inspect(path).map_err(|_| "conflict")?;
    if info.permissions().readonly() {
        return Err("read_only");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.nlink() != 1 {
            return Err("linked_file");
        }
    }
    if raw(path)?.as_slice() != baseline {
        return Err("conflict");
    }
    Ok(info)
}

// Ordinary local user-selected files only. A path check is not a hostile-directory lock.
pub fn replace(path: &Path, baseline: Option<&[u8]>, bytes: &[u8]) -> ResultCode<()> {
    if !markdown(path) || !path.is_absolute() {
        return Err("extension");
    }
    if bytes.len() > LIMIT {
        return Err("too_large");
    }
    let dir = path.parent().ok_or("write_failed")?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| "write_failed")?;
    tmp.write_all(bytes).map_err(|_| "write_failed")?;
    tmp.flush().map_err(|_| "write_failed")?;
    tmp.as_file().sync_all().map_err(|_| "write_failed")?;
    if let Some(expected) = baseline {
        let info = check_target(path, expected)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = info.permissions().mode() & 0o777;
            tmp.as_file()
                .set_permissions(fs::Permissions::from_mode(mode))
                .map_err(|_| "write_failed")?;
        }
        #[cfg(not(unix))]
        let _ = info;
        tmp.persist(path).map_err(|_| "write_failed")?;
    } else {
        tmp.persist_noclobber(path)
            .map_err(|e| match e.error.kind() {
                std::io::ErrorKind::AlreadyExists => "exists",
                _ => "write_failed",
            })?;
    }
    Ok(())
}

pub fn incoming(arg: &std::ffi::OsStr, cwd: &Path) -> Option<PathBuf> {
    let name = arg.to_str()?;
    if name.is_empty() || name.starts_with('-') || name.chars().any(char::is_control) {
        return None;
    }
    let path = cwd.join(arg);
    (path.is_absolute() && markdown(&path)).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_roundtrip() {
        for input in ["", "café text\n", "\u{feff}test\r\ncafé line\r\n", "a\r\nb"] {
            let (body, format) = decode(input.as_bytes()).unwrap();
            assert_eq!(format.file_bytes(&body).unwrap(), input.as_bytes());
        }
    }

    #[test]
    fn no_silent_recoding() {
        for input in [&b"\xff"[..], b"a\r\nb\n", b"a\rb", b"a\0b"] {
            assert!(decode(input).is_err());
        }
        assert!(Format::default().encode(&"a".repeat(LIMIT + 1)).is_err());
    }

    #[test]
    fn conflict_and_noclobber_preserve_original() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("note.md");
        replace(&path, None, b"one").unwrap();
        assert_eq!(replace(&path, None, b"lost"), Err("exists"));
        assert_eq!(replace(&path, Some(b"older"), b"lost"), Err("conflict"));
        assert_eq!(raw(&path).unwrap(), b"one");
        replace(&path, Some(b"one"), b"two").unwrap();
        assert_eq!(raw(&path).unwrap(), b"two");
    }

    #[cfg(windows)]
    #[test]
    fn restrict_windows_namespaces() {
        for raw in [
            r"\\host\data\one.md",
            r"C:\a:b.md",
            r"C:\NUL.md",
            r"\\?\C:\note.md",
        ] {
            assert!(!markdown(Path::new(raw)));
        }
        assert!(markdown(Path::new(r"C:\notes\one.md")));
    }

    #[test]
    fn arguments_resolve_against_sender() {
        let root = tempfile::tempdir().unwrap();
        let name = "café 1.MD";
        assert_eq!(
            incoming(name.as_ref(), root.path()),
            Some(root.path().join(name))
        );
        for arg in ["x\u{202e}t.md", "-bad.md", "test.html", "a\nb.md", ""] {
            assert!(incoming(arg.as_ref(), root.path()).is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn reject_links_and_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("one.md");
        let alias = dir.path().join("other.md");
        fs::write(&path, b"text").unwrap();
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        assert!(raw(&alias).is_err());
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&path, perms).unwrap();
        assert_eq!(replace(&path, Some(b"text"), b"oops"), Err("read_only"));
    }
}
