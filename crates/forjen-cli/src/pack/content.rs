//! What a file of a pack holds, as the text the rest of FORJEN handles. Most files are text and are kept
//! as they are. Two kinds are not plain text, and each is admitted narrowly:
//!
//! - an **image** of a skill (`skills/<name>/assets/…`, PNG, JPEG, GIF or WebP by its first bytes and its
//!   extension alike), kept as `\0forjen-asset\0` and its bytes in base64;
//! - a **script** the pack declares by path in `pack.toml` (`executables`), readable text that starts
//!   with `#!`, kept as `\0forjen-executable\0` and its text, and written with its execute bits.
//!
//! A NUL never starts a text file of a pack (text with a NUL is refused), so neither form can be taken for
//! text or made from it. Digests, history and ownership are over these forms; only the disk sees bytes and
//! modes. An undeclared executable, any other binary, and an image anywhere else are still refused.

use std::borrow::Cow;
use std::path::Path;

const ASSET: &str = "\u{0}forjen-asset\u{0}";
const SCRIPT: &str = "\u{0}forjen-executable\u{0}";

/// The extensions of the images a skill may carry, by what their first bytes say they are.
const IMAGES: &[(&str, &[&str])] = &[("png", &["png"]), ("jpeg", &["jpg", "jpeg"]), ("gif", &["gif"]), ("webp", &["webp"])];

/// What the first bytes say an image is.
fn image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// Where an image may be: among a skill's assets, with the extension of what it is.
pub fn image_allowed(path: &str, bytes: &[u8]) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let placed = parts.len() >= 4 && parts[0] == "skills" && parts[2] == "assets";
    let extension = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let kind = image(bytes);
    placed && IMAGES.iter().any(|(k, extensions)| Some(*k) == kind && extensions.contains(&extension.as_str()))
}

pub fn asset(bytes: &[u8]) -> String {
    format!("{ASSET}{}", base64(bytes))
}

pub fn script(text: &str) -> String {
    format!("{SCRIPT}{text}")
}

/// The text a reviewer reads: a text file, or a script's text. None for an image.
pub fn readable(content: &str) -> Option<&str> {
    if content.starts_with(ASSET) { None } else { Some(content.strip_prefix(SCRIPT).unwrap_or(content)) }
}

pub fn is_image(content: &str) -> bool {
    content.starts_with(ASSET)
}

pub fn is_script(content: &str) -> bool {
    content.starts_with(SCRIPT)
}

/// The bytes on disk, and whether they are run.
pub fn to_disk(content: &str) -> (Cow<'_, [u8]>, bool) {
    if let Some(encoded) = content.strip_prefix(ASSET) {
        return (Cow::Owned(unbase64(encoded).unwrap_or_default()), false);
    }
    match content.strip_prefix(SCRIPT) {
        Some(text) => (Cow::Borrowed(text.as_bytes()), true),
        None => (Cow::Borrowed(content.as_bytes()), false),
    }
}

/// A file as FORJEN wrote it, read back into the same form: a script by its execute bits, an image by
/// its bytes. None for what is neither text nor an image. `path` is the pack's, or where an agent keeps
/// the skill (`.claude/skills/…`).
pub fn from_disk(path: &str, bytes: Vec<u8>, executable: bool) -> Option<String> {
    if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
        let in_pack = path.match_indices("skills/").find(|(at, _)| *at == 0 || path[..*at].ends_with('/')).map(|(at, _)| &path[at..]);
        return in_pack.is_some_and(|rel| image_allowed(rel, &bytes)).then(|| asset(&bytes));
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(if executable && text.starts_with("#!") { script(&text) } else { text })
}

/// Reads a file into its form.
pub fn read(full: &Path, path: &str) -> Result<String, String> {
    let bytes = std::fs::read(full).map_err(|e| format!("{path}: {e}"))?;
    from_disk(path, bytes, executable(full)).ok_or_else(|| format!("{path}: neither text nor an image a skill may carry"))
}

/// Writes a file whole, with its execute bits when it is a script.
pub fn write(full: &Path, content: &str) -> Result<(), String> {
    let (bytes, run) = to_disk(content);
    // A script is executable before it takes its path: never seen there as plain text.
    if run { crate::materialize::write_atomic_then(full, &bytes, &set_executable) } else { crate::materialize::write_atomic(full, &bytes) }
}

#[cfg(unix)]
pub fn executable(full: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::symlink_metadata(full).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub fn executable(_: &Path) -> bool {
    false
}

#[cfg(unix)]
fn set_executable(full: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(full, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("{}: {e}", full.display()))
}

#[cfg(not(unix))]
fn set_executable(_: &Path) -> Result<(), String> {
    Ok(())
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| ALPHABET.iter().position(|a| *a == c).map(|p| p as u32);
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in text.as_bytes().chunks(4) {
        let kept = chunk.iter().take_while(|c| **c != b'=').count();
        if chunk.len() != 4 || kept < 2 {
            return None;
        }
        let mut n = 0u32;
        for (i, c) in chunk[..kept].iter().enumerate() {
            n |= value(*c)? << (18 - 6 * i);
        }
        out.extend((0..kept - 1).map(|i| (n >> (16 - 8 * i)) as u8));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_and_a_script_keep_their_bytes_and_their_mode_through_the_text_form() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", b"\x00\xff\x10\x80\x7f"] {
            assert_eq!(unbase64(&base64(bytes)).as_deref(), Some(bytes), "{bytes:?}");
        }
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0, 1, 2, 255]].concat();
        assert!(image_allowed("skills/a/assets/x/logo.png", &png));
        assert!(!image_allowed("skills/a/assets/logo.jpg", &png), "the extension says what it is");
        assert!(!image_allowed("skills/a/logo.png", &png), "only among a skill's assets");
        assert!(!image_allowed("rules/logo.png", &png));
        assert!(!image_allowed("skills/a/assets/tool.png", b"\x7fELF\x02\x01\x01\x00\x00"), "a binary named as an image is not one");

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("logo.png");
        write(&file, &asset(&png)).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), png);
        assert_eq!(read(&file, "skills/a/assets/logo.png").unwrap(), asset(&png));
        let run = dir.path().join("tool");
        write(&run, &script("#!/bin/sh\necho hi\n")).unwrap();
        assert_eq!(std::fs::read_to_string(&run).unwrap(), "#!/bin/sh\necho hi\n");
        #[cfg(unix)]
        assert_eq!(read(&run, "skills/a/scripts/tool").unwrap(), script("#!/bin/sh\necho hi\n"), "read back as written, mode and all");
        assert_eq!(readable(&script("#!/bin/sh\n")), Some("#!/bin/sh\n"));
        assert_eq!(readable(&asset(&png)), None);
        assert!(read(&dir.path().join("logo.png"), "skills/a/notes.md").is_err(), "an image elsewhere is not read as one");
        assert_eq!(read(&file, ".claude/skills/a/assets/logo.png").unwrap(), asset(&png), "where an agent keeps the skill");
    }
}
