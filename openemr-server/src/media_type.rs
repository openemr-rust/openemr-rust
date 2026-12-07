//! The media type of an uploaded file, told from its content (`spec/api`
//! `AP6.97`).

const OCTETS: &str = "application/octet-stream";

/// The media type of `content`.
#[must_use]
pub fn of(content: &[u8]) -> &'static str {
    signature(content).unwrap_or_else(|| text(content))
}

fn signature(content: &[u8]) -> Option<&'static str> {
    const SIGNATURES: [(&[u8], &str); 7] = [
        (b"%PDF-", "application/pdf"),
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"II*\0", "image/tiff"),
        (b"MM\0*", "image/tiff"),
    ];
    if content.get(128..132) == Some(b"DICM") {
        return Some("application/dicom");
    }
    if content.starts_with(b"PK\x03\x04") {
        return Some(zip(content));
    }
    SIGNATURES
        .iter()
        .find(|(start, _)| content.starts_with(start))
        .map(|(_, kind)| *kind)
}

/// A ZIP, unless its first entry is one an office document begins with.
fn zip(content: &[u8]) -> &'static str {
    const OFFICE: [&[u8]; 5] = [
        b"[Content_Types].xml",
        b"_rels/",
        b"word/",
        b"xl/",
        b"mimetype",
    ];
    // A local file header is 30 bytes, then the entry's name.
    let name = content.get(30..).unwrap_or_default();
    if OFFICE.iter().any(|start| name.starts_with(start)) {
        OCTETS
    } else {
        "application/zip"
    }
}

fn text(content: &[u8]) -> &'static str {
    let control = |b: &u8| *b < 0x20 && !matches!(*b, b'\t' | b'\n' | b'\r' | 0x0c);
    if content.is_empty() || content.iter().any(control) {
        return OCTETS;
    }
    let start = content
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(content)
        .trim_ascii_start();
    if start.starts_with(b"<?xml") {
        "text/xml"
    } else if start.starts_with(b"<?php") {
        "text/x-php"
    } else if start.starts_with(b"<") {
        "text/html"
    } else if start.starts_with(b"#!") {
        "text/x-shellscript"
    } else if matches!(start.first(), Some(b'{' | b'['))
        && serde_json::from_slice::<serde_json::Value>(start).is_ok()
    {
        "application/json"
    } else {
        "text/plain"
    }
}

#[cfg(test)]
mod tests {
    use super::of;

    #[test]
    fn the_content_decides() {
        for (content, kind) in [
            (&b"%PDF-1.4 x"[..], "application/pdf"),
            (b"\x89PNG\r\n\x1a\n\0\0", "image/png"),
            (b"\xff\xd8\xff\xe0\0", "image/jpeg"),
            (b"Synthetic note\n", "text/plain"),
            (b"caf\xe9\n", "text/plain"),
            (b"  <!DOCTYPE html><html>", "text/html"),
            (b"\xef\xbb\xbf<script>x</script>", "text/html"),
            (b"<svg xmlns='x'/>", "text/html"),
            (b"<?xml version='1.0'?>", "text/xml"),
            (b"<?php echo 1;", "text/x-php"),
            (b"#!/bin/sh\n", "text/x-shellscript"),
            (b"{\"a\": 1}", "application/json"),
            (b"{not json", "text/plain"),
            (b"MZ\x90\0\x03\0", "application/octet-stream"),
            (b"", "application/octet-stream"),
        ] {
            assert_eq!(of(content), kind, "{content:?}");
        }
    }

    #[test]
    fn an_office_document_is_not_a_plain_zip() {
        let entry = |name: &str| {
            let mut file = b"PK\x03\x04".to_vec();
            file.resize(30, 0);
            file.extend_from_slice(name.as_bytes());
            file
        };
        assert_eq!(of(&entry("notes.txt")), "application/zip");
        assert_eq!(
            of(&entry("[Content_Types].xml")),
            "application/octet-stream"
        );
    }
}
