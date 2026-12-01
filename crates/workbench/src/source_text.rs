//! Source-text decoding for language analysis input. The authorized Phase 2
//! store owns file bytes and reports encoding metadata; this module converts
//! those bytes to analysis text deterministically — UTF-8 (with optional BOM)
//! and Windows-1252, matching the frontend codec in `apps/studio/src/encoding.ts`.
//! Undetermined bytes decode through the Windows-1252 view (the same
//! byte-exact latin-1-adjacent convention the frontend uses for round-trips);
//! analysis only ever reads the decoded text and never rewrites it.

/// The Windows-1252 high-byte code points (0x80..=0xFF). The five undefined
/// bytes decode to U+FFFD, exactly like the frontend codec.
const WINDOWS_1252_HIGH: [char; 128] = [
    '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}', '\u{017D}', '\u{FFFD}',
    '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    '\u{00A0}', '\u{00A1}', '\u{00A2}', '\u{00A3}', '\u{00A4}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{00AA}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{00AF}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{00B9}', '\u{00BA}', '\u{00BB}', '\u{00BC}', '\u{00BD}', '\u{00BE}', '\u{00BF}',
    '\u{00C0}', '\u{00C1}', '\u{00C2}', '\u{00C3}', '\u{00C4}', '\u{00C5}', '\u{00C6}', '\u{00C7}',
    '\u{00C8}', '\u{00C9}', '\u{00CA}', '\u{00CB}', '\u{00CC}', '\u{00CD}', '\u{00CE}', '\u{00CF}',
    '\u{00D0}', '\u{00D1}', '\u{00D2}', '\u{00D3}', '\u{00D4}', '\u{00D5}', '\u{00D6}', '\u{00D7}',
    '\u{00D8}', '\u{00D9}', '\u{00DA}', '\u{00DB}', '\u{00DC}', '\u{00DD}', '\u{00DE}', '\u{00DF}',
    '\u{00E0}', '\u{00E1}', '\u{00E2}', '\u{00E3}', '\u{00E4}', '\u{00E5}', '\u{00E6}', '\u{00E7}',
    '\u{00E8}', '\u{00E9}', '\u{00EA}', '\u{00EB}', '\u{00EC}', '\u{00ED}', '\u{00EE}', '\u{00EF}',
    '\u{00F0}', '\u{00F1}', '\u{00F2}', '\u{00F3}', '\u{00F4}', '\u{00F5}', '\u{00F6}', '\u{00F7}',
    '\u{00F8}', '\u{00F9}', '\u{00FA}', '\u{00FB}', '\u{00FC}', '\u{00FD}', '\u{00FE}', '\u{00FF}',
];

/// Decode file bytes with the store's reported encoding into analysis text.
/// Line endings are preserved verbatim; the decoder never normalizes.
pub fn decode_source_text(bytes: &[u8], encoding: &str) -> String {
    match encoding {
        "utf-8" => String::from_utf8_lossy(bytes).into_owned(),
        "utf-8-bom" => {
            let without_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
            String::from_utf8_lossy(without_bom).into_owned()
        }
        // The store reports windows-1252 explicitly, and undetermined legacy
        // bytes decode through the same single-byte view for analysis.
        "windows-1252" | "undetermined" => bytes
            .iter()
            .map(|byte| match byte {
                0x00..=0x7F => *byte as char,
                high => WINDOWS_1252_HIGH[(high - 0x80) as usize],
            })
            .collect(),
        other => {
            let _ = other;
            // Unknown encodings must never occur (the store validates), but
            // the decoder fails closed to the byte-exact latin-1 view rather
            // than guessing UTF-8.
            bytes.iter().map(|byte| *byte as char).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_decodes_verbatim() {
        let text = "Sub M()\r\n' café straße\r\n";
        assert_eq!(decode_source_text(text.as_bytes(), "utf-8"), text);
    }

    #[test]
    fn utf8_bom_is_stripped_for_analysis() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("Sub M()\r\n".as_bytes());
        assert_eq!(decode_source_text(&bytes, "utf-8-bom"), "Sub M()\r\n");
    }

    #[test]
    fn windows_1252_matches_the_frontend_codec() {
        // é = 0xE9, ’ = 0x92, € = 0x80, and the undefined 0x81 -> U+FFFD.
        let bytes = [0x43, 0x61, 0x66, 0xE9, 0x92, 0x80, 0x81];
        assert_eq!(
            decode_source_text(&bytes, "windows-1252"),
            "Caf\u{e9}\u{2019}\u{20ac}\u{fffd}"
        );
    }

    #[test]
    fn undetermined_decodes_through_the_1252_view() {
        let bytes = [0x43, 0x61, 0x66, 0xE9];
        assert_eq!(decode_source_text(&bytes, "undetermined"), "Caf\u{e9}");
    }

    #[test]
    fn line_endings_are_preserved_verbatim() {
        let text = "a\r\nb\nc";
        assert_eq!(decode_source_text(text.as_bytes(), "windows-1252"), text);
    }
}
