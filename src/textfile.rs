//! Reading and writing text files the way they were found: Windows line
//! endings and the byte order mark are put back when saving.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Format {
    pub crlf: bool,
    pub bom: bool,
}

pub struct Decoded {
    pub text: String,
    pub format: Format,
    /// The file was in an older encoding; saving turns it into UTF-8.
    pub converted: bool,
}

const BOM: &str = "\u{FEFF}";

/// What the bytes 0x80 to 0x9F stand for in Windows-1252. The others are
/// the same as in Unicode.
const WINDOWS_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', //
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

pub fn decode(bytes: &[u8]) -> Decoded {
    let utf16 = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|b| of([b[0], b[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    let (text, converted) = if bytes.starts_with(&[0xFF, 0xFE]) {
        (utf16(u16::from_le_bytes), true)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        (utf16(u16::from_be_bytes), true)
    } else {
        match std::str::from_utf8(bytes) {
            Ok(s) => (s.to_string(), false),
            // Not UTF-8: old Western European files are the likely case, and
            // this way no accent is lost, unlike with replacement symbols.
            Err(_) => {
                let to_char = |b: &u8| if (0x80..0xA0).contains(b) { WINDOWS_1252[usize::from(b - 0x80)] } else { char::from(*b) };
                (bytes.iter().map(to_char).collect(), true)
            }
        }
    };
    let bom = text.starts_with(BOM);
    let text = text.strip_prefix(BOM).unwrap_or(&text);
    let windows = text.matches("\r\n").count();
    let format = Format { crlf: windows > 0 && windows * 2 >= text.matches('\n').count(), bom };
    Decoded { text: text.replace("\r\n", "\n"), format, converted }
}

pub fn encode(text: &str, format: Format) -> String {
    let text = if format.crlf { text.replace('\n', "\r\n") } else { text.to_string() };
    if format.bom { format!("{BOM}{text}") } else { text }
}

/// Write a file, and wait until it has really reached the disk.
pub fn write(path: &Path, contents: &str) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()
}

/// Stands for the contents of a file, to notice when another program changes
/// it.
pub fn mark(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_files_come_back_unchanged() {
        for s in ["été\nfin", "été\r\nfin\r\n", "\u{FEFF}# Titre\r\n", ""] {
            let d = decode(s.as_bytes());
            assert!(!d.converted && !d.text.contains('\r') && !d.text.starts_with(BOM));
            assert_eq!(encode(&d.text, d.format), s);
        }
    }

    #[test]
    fn older_encodings_keep_their_accents() {
        let d = decode(b"\x93caf\xE9\x94 \x80\r\n");
        assert!(d.converted);
        assert_eq!(d.text, "“café” €\n");
        let utf16: Vec<u8> = "\u{FEFF}été".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode(&utf16).text, "été");
    }
}
