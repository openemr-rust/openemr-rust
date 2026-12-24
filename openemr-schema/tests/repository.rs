//! Repository documents checked against the code (`W0.4`): the crypto
//! inventory against `Cargo.lock` (`W0.28`), the audit register's ids, and
//! the spec register's "written" ranges against the requirements in each
//! spec file, and every document against duplicated parts (one title, each
//! requirement id defined once).

use std::collections::BTreeSet;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Crates that do cryptography or exist to support it. A new one in
/// `Cargo.lock` must be added here and to the inventory.
const CRYPTO: &[&str] = &[
    "aead",
    "aes",
    "aes-gcm",
    "argon2",
    "aws-lc-rs",
    "aws-lc-sys",
    "base64ct",
    "bcrypt",
    "blake2",
    "block-padding",
    "blowfish",
    "cbc",
    "chacha20",
    "cipher",
    "cmov",
    "cookie",
    "crypto-bigint",
    "crypto-common",
    "ctr",
    "ctutils",
    "der",
    "digest",
    "ecdsa",
    "ed25519-dalek",
    "elliptic-curve",
    "ff",
    "getrandom",
    "ghash",
    "group",
    "hash2curve",
    "hkdf",
    "hmac",
    "hybrid-array",
    "inout",
    "keccak",
    "mcf",
    "md-5",
    "md5",
    "p256",
    "password-hash",
    "pbkdf2",
    "phc",
    "pkcs8",
    "polyval",
    "primefield",
    "primeorder",
    "rand",
    "rand_chacha",
    "rand_core",
    "rfc6979",
    "ring",
    "rsa",
    "rustls",
    "rustls-webpki",
    "scrypt",
    "sec1",
    "sha-crypt",
    "sha1",
    "sha2",
    "sha3",
    "signature",
    "spki",
    "subtle",
    "tokio-rustls",
    "universal-hash",
    "webpki-roots",
    "x25519-dalek",
    "zeroize",
];

fn lock_names() -> BTreeSet<String> {
    read("Cargo.lock")
        .lines()
        .filter_map(|line| line.strip_prefix("name = \""))
        .filter_map(|rest| rest.strip_suffix('"'))
        .map(str::to_owned)
        .collect()
}

/// The crates named in the first column of the inventory's table, leaving
/// out what is in parentheses (features).
fn inventory_names() -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in read("spec/crypto-inventory.md").lines() {
        let Some(first) = line
            .strip_prefix("| ")
            .and_then(|rest| rest.split(" | ").next())
        else {
            continue;
        };
        let mut depth = 0;
        let mut outside = String::new();
        for c in first.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ if depth == 0 => outside.push(c),
                _ => {}
            }
        }
        for (i, part) in outside.split('`').enumerate() {
            if i % 2 == 1 {
                names.insert(part.to_owned());
            }
        }
    }
    names
}

#[test]
fn the_crypto_inventory_matches_cargo_lock() {
    let lock = lock_names();
    let inventory = inventory_names();
    let unlisted: Vec<&str> = CRYPTO
        .iter()
        .copied()
        .filter(|name| lock.contains(*name) && !inventory.contains(*name))
        .collect();
    assert_eq!(
        unlisted,
        Vec::<&str>::new(),
        "in Cargo.lock, not in spec/crypto-inventory.md"
    );
    let gone: Vec<&String> = inventory
        .iter()
        .filter(|name| !lock.contains(*name))
        .collect();
    assert_eq!(
        gone,
        Vec::<&String>::new(),
        "in spec/crypto-inventory.md, not in Cargo.lock"
    );
}

fn markdown_files() -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![root()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("dir").flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if !name.starts_with('.')
                    && !matches!(
                        name.as_str(),
                        "target" | "node_modules" | "upstream" | "build" | "test-results"
                    )
                {
                    pending.push(path);
                }
            } else if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            {
                found.push(
                    path.strip_prefix(root())
                        .expect("relative")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    found.sort();
    found
}

/// The `# ` title lines of a Markdown document, outside fenced code.
fn titles(text: &str) -> usize {
    let mut fenced = false;
    let mut count = 0;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced && line.starts_with("# ") {
            count += 1;
        }
    }
    count
}

#[test]
fn every_document_has_one_title_and_defines_each_requirement_once() {
    for path in markdown_files() {
        let text = read(&path);
        assert!(
            titles(&text) <= 1,
            "{path} has {} titles: is part of it duplicated?",
            titles(&text)
        );
        let mut seen = BTreeSet::new();
        for (at, _) in text.match_indices("- **") {
            let rest = &text[at + 4..];
            let Some(end) = rest.find("**") else { continue };
            let id = &rest[..end];
            let looks_like_id = id.contains('.')
                && id.split('.').all(|part| {
                    !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric())
                })
                && id.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && id.chars().last().is_some_and(|c| c.is_ascii_digit());
            if looks_like_id {
                assert!(seen.insert(id.to_owned()), "{path} defines {id} twice");
            }
        }
    }
}

/// Every `W-<n>` written anywhere in the documents.
fn finding_ids(text: &str) -> BTreeSet<u32> {
    let bytes = text.as_bytes();
    let mut ids = BTreeSet::new();
    for (at, _) in text.match_indices("W-") {
        if at > 0 && bytes[at - 1].is_ascii_alphanumeric() {
            continue;
        }
        let digits: String = text[at + 2..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(n) = digits.parse() {
            ids.insert(n);
        }
    }
    ids
}

#[test]
fn the_audit_register_is_whole_and_every_finding_named_exists() {
    let register = read("spec/audit.md");
    let mut rows = Vec::new();
    for line in register.lines().filter(|l| l.starts_with("| W-")) {
        let cells: Vec<&str> = line.split(" | ").collect();
        let id: u32 = cells[0].trim_start_matches("| W-").parse().expect("id");
        let status = cells[1];
        let closed = status.strip_prefix("closed ").is_some_and(|date| {
            date.len() == 10 && date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-'
        });
        assert!(status == "open" || closed, "W-{id:02}: status {status:?}");
        assert!(
            cells.len() >= 5 && !cells[4].trim_end_matches(" |").trim().is_empty(),
            "W-{id:02}: no resolution"
        );
        rows.push(id);
    }
    let expected: Vec<u32> = (1..=u32::try_from(rows.len()).expect("count")).collect();
    assert_eq!(rows, expected, "findings are numbered from 1 without gaps");
    for path in markdown_files() {
        for id in finding_ids(&read(&path)) {
            assert!(
                rows.contains(&id),
                "{path} names W-{id:02}, which the register does not hold"
            );
        }
    }
}

/// The ids `**PREFIX.N**` a spec file defines.
fn defined(text: &str, prefix: &str) -> BTreeSet<u32> {
    let marker = format!("**{prefix}.");
    text.match_indices(&marker)
        .filter_map(|(at, _)| {
            let rest = &text[at + marker.len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            rest[digits.len()..]
                .starts_with("**")
                .then(|| digits.parse().ok())
                .flatten()
        })
        .collect()
}

/// The ids a "written: `P.a`–`P.b`, `P.c`" claim covers.
fn claimed(claim: &str, prefix: &str) -> BTreeSet<u32> {
    let number = |s: &str| -> u32 {
        s.trim()
            .trim_matches('`')
            .strip_prefix(&format!("{prefix}."))
            .expect("prefix")
            .parse()
            .expect("number")
    };
    let mut ids = BTreeSet::new();
    for part in claim.split(", ") {
        if let Some((from, to)) = part.split_once('–') {
            ids.extend(number(from)..=number(to));
        } else {
            ids.insert(number(part));
        }
    }
    ids
}

/// The areas (`## ` headings) of a spec document that define requirements,
/// with how many.
fn areas(text: &str) -> Vec<(String, usize)> {
    let mut areas: Vec<(String, usize)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("## ") {
            areas.push((name.to_owned(), 0));
        } else if line.starts_with("- **")
            && line.contains(|c: char| c.is_ascii_digit())
            && line[4..].split("**").next().is_some_and(|id| {
                id.split_once('.').is_some_and(|(prefix, n)| {
                    prefix.starts_with(|c: char| c.is_ascii_uppercase())
                        && n.bytes().all(|b| b.is_ascii_digit())
                })
            })
            && let Some(area) = areas.last_mut()
        {
            area.1 += 1;
        }
    }
    areas.retain(|(_, count)| *count > 0);
    areas
}

/// `W0.12`: every area has a row, which counts its requirements.
#[test]
fn the_parity_matrix_has_every_area() {
    let matrix = read("spec/parity-matrix.md");
    let mut listed = BTreeSet::new();
    let mut counts = std::collections::BTreeMap::new();
    for part in matrix.split("\nFrom [`").skip(1) {
        let (path, rows) = part.split_once('`').expect("a document's name");
        listed.insert(path.to_owned());
        let rows: Vec<Vec<&str>> = rows
            .lines()
            .take_while(|line| !line.starts_with("## "))
            .filter(|line| line.contains(" of "))
            .map(|line| line.trim_matches('|').split(" | ").map(str::trim).collect())
            .collect();
        let found: Vec<(String, usize)> = rows
            .iter()
            .map(|row| {
                let count = row[2].rsplit(' ').next().and_then(|n| n.parse().ok());
                (row[0].to_owned(), count.expect("a count"))
            })
            .collect();
        assert_eq!(found, areas(&read(&format!("spec/{path}"))), "{path}");
        for row in rows {
            let all = |cell: &str| {
                let (some, of) = cell.split_once(" of ").expect("n of m");
                some == of
            };
            let level = match (all(row[3]), all(row[2])) {
                (true, _) => "Parity-tested",
                (_, true) => "Implemented",
                _ => "Specified",
            };
            assert_eq!(row[4], level, "{path}: {}", row[0]);
            *counts.entry(level).or_insert(0) += 1;
        }
    }
    for (level, count) in counts {
        let total = format!("\n| {level} | {count} |\n");
        assert!(matrix.contains(&total), "{level}: {count}");
    }
    let documents: BTreeSet<String> = markdown_files()
        .into_iter()
        .filter_map(|path| path.strip_prefix("spec/").map(str::to_owned))
        .filter(|path| path.contains('/') && !areas(&read(&format!("spec/{path}"))).is_empty())
        .collect();
    assert_eq!(listed, documents);
}

#[test]
fn the_spec_register_matches_the_spec_files() {
    let index = read("spec/index.md");
    for line in index.lines().filter(|l| l.starts_with("| `")) {
        let cells: Vec<&str> = line.trim_matches('|').split(" | ").map(str::trim).collect();
        let prefix = cells[0].trim_matches('`');
        let state = cells[3];
        let file = cells[2]
            .split("](")
            .nth(1)
            .and_then(|rest| rest.split(')').next())
            .map(|path| format!("spec/{path}"));
        if state == "planned" {
            let named = cells[2].trim_matches('`');
            assert!(
                !root().join("spec").join(named).exists(),
                "{prefix} is planned but spec/{named} exists"
            );
            continue;
        }
        let Some(claim) = state.split_once("written: ").map(|(_, c)| c) else {
            continue;
        };
        let file = file.unwrap_or_else(|| panic!("{prefix}: no file link"));
        // A prefix's requirements may span the documents of its directory
        // (`spec/access/index.md` and `spec/access/oauth2.md`).
        let mut text = read(&file);
        if let Some(dir) = file.strip_suffix("/index.md").filter(|d| *d != "spec") {
            let mut others: Vec<_> = std::fs::read_dir(root().join(dir))
                .expect("spec directory")
                .map(|e| e.expect("entry").path())
                .filter(|p| p.extension().is_some_and(|x| x == "md") && !p.ends_with("index.md"))
                .collect();
            others.sort();
            for other in others {
                text.push('\n');
                text.push_str(&std::fs::read_to_string(other).expect("read"));
            }
        }
        assert_eq!(
            defined(&text, prefix),
            claimed(claim, prefix),
            "{prefix}: the register says {claim}"
        );
    }
    let w0 = defined(&index, "W0");
    let expected: BTreeSet<u32> = (1..=u32::try_from(w0.len()).expect("count")).collect();
    assert_eq!(w0, expected, "W0 is numbered from 1 without gaps");
}
