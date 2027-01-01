//! Replay and explicit recording against the PHP oracle (W0.12).
use super::*;

/// A request recorded against PHP OpenEMR 8.6.0.
#[derive(Debug, serde::Deserialize)]
struct GoldenCase {
    name: String,
    method: String,
    path: String,
    form: Option<String>,
    json: Option<serde_json::Value>,
    raw_json: Option<String>,
    #[serde(default)]
    varies: Vec<String>,
    /// Request headers beyond the body's content type.
    #[serde(default)]
    headers: std::collections::BTreeMap<String, String>,
    /// JSON pointers (a segment `*` for every element) of members OpenEMR's
    /// source has that the recorded image predates: taken out of this
    /// server's answer before it is compared.
    #[serde(default)]
    newer: Vec<String>,
    /// JSON pointers (as `newer`) of members the recorded image has that
    /// OpenEMR's source at the parity commit does not: taken out of the
    /// recorded answer before it is compared.
    #[serde(default)]
    later: Vec<String>,
    /// JSON pointers of arrays whose order neither side promises: sorted,
    /// on both sides, before they are compared.
    #[serde(default)]
    unordered: Vec<String>,
    /// A file sent as `multipart/form-data`.
    #[serde(default)]
    upload: Option<GoldenUpload>,
    /// `"staff"`: sent with a staff user's bearer token, from
    /// `golden/token.sh` when recording and the password grant here.
    auth: Option<String>,
    /// The suite's directory, set when the cases are read.
    #[serde(skip)]
    dir: String,
}

/// The file part of a case's `multipart/form-data` body.
#[derive(Debug, serde::Deserialize)]
struct GoldenUpload {
    /// The form field's name.
    field: String,
    /// The file's name, as the client gives it.
    name: String,
    /// The file's text.
    #[serde(default)]
    content: String,
}

const GOLDEN_BOUNDARY: &str = "golden-boundary-6b1f";

fn golden_multipart(upload: &GoldenUpload) -> (Vec<(&'static str, String)>, Vec<u8>) {
    let GoldenUpload {
        field,
        name,
        content,
    } = upload;
    let body = format!(
        "--{GOLDEN_BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n{content}\r\n--{GOLDEN_BOUNDARY}--\r\n"
    );
    let content_type = format!("multipart/form-data; boundary={GOLDEN_BOUNDARY}");
    (vec![("content-type", content_type)], body.into_bytes())
}

/// The headers a case compares.
const GOLDEN_HEADERS: [&str; 7] = [
    "content-disposition",
    "content-type",
    "cache-control",
    "pragma",
    "www-authenticate",
    "location",
    "allow",
];

const GOLDEN_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden");

/// The suites, each a directory of `GOLDEN_ROOT`.
const GOLDEN_SUITES: [&str; 2] = ["oauth", "api"];

fn golden_cases() -> Vec<GoldenCase> {
    let mut all = Vec::new();
    for suite in GOLDEN_SUITES {
        let dir = format!("{GOLDEN_ROOT}/{suite}");
        let text = std::fs::read_to_string(format!("{dir}/cases.json")).expect("cases");
        let cases: Vec<GoldenCase> = serde_json::from_str(&text).expect("cases json");
        all.extend(cases.into_iter().map(|case| GoldenCase {
            dir: dir.clone(),
            ..case
        }));
    }
    all
}

/// Each case's recorded answer, in the cases' order; or, when any cannot be
/// read, every one that cannot, by its path (which has its suite and name).
fn golden_recorded(cases: &[GoldenCase]) -> Result<Vec<serde_json::Value>, String> {
    let mut answers = Vec::with_capacity(cases.len());
    let mut unread = Vec::new();
    for case in cases {
        let path = format!("{}/{}.json", case.dir, case.name);
        let answer = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
        match answer {
            Ok(answer) => answers.push(answer),
            Err(e) => unread.push(format!("{path}: {e}")),
        }
    }
    if unread.is_empty() {
        Ok(answers)
    } else {
        Err(unread.join("\n"))
    }
}

/// Every case has its recorded answer and every recorded answer its case, so
/// the replay leaves none out (`W0.12`); one that is missing is named.
#[test]
fn every_golden_case_is_recorded() {
    let mut cases = golden_cases();
    golden_recorded(&cases).expect("recorded answers");
    for (name, rules) in golden_documented().as_object().expect("exceptions") {
        assert!(
            name == "*" || cases.iter().any(|case| case.name == *name),
            "unknown case {name}"
        );
        for rule in rules.as_array().expect("list of differences") {
            let part = rule["part"].as_str().expect("part");
            assert!(
                matches!(part, "status" | "body")
                    || part
                        .strip_prefix("header:")
                        .is_some_and(|key| GOLDEN_HEADERS.contains(&key)),
                "unknown part {part}"
            );
            assert!(
                rule.get("expected").is_some(),
                "missing expectation for {name} {part}"
            );
        }
    }
    let mut listed = std::collections::BTreeSet::new();
    for case in &cases {
        let path = format!("{}/{}.json", case.dir, case.name);
        assert!(listed.insert(path), "two cases named {}", case.name);
    }
    for suite in GOLDEN_SUITES {
        for file in std::fs::read_dir(format!("{GOLDEN_ROOT}/{suite}")).expect("suite") {
            let name = file.expect("file").file_name();
            let name = name.to_str().expect("name");
            let path = format!("{GOLDEN_ROOT}/{suite}/{name}");
            assert!(
                ["cases.json", "differences.json"].contains(&name) || listed.contains(&path),
                "{path} is no case's answer"
            );
        }
    }
    cases[1].name = "no-such-recording".into();
    let unread = golden_recorded(&cases).expect_err("one is missing");
    assert_eq!(unread.lines().count(), 1, "{unread}");
    assert!(unread.contains("/no-such-recording.json: "), "{unread}");
}

/// A response as recorded: status, the compared headers, the body (JSON
/// when it is JSON, else `{"text": …}`), the varying members replaced.
fn golden_answer(
    case: &GoldenCase,
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
) -> serde_json::Value {
    let mut kept = serde_json::Map::new();
    for (name, value) in headers {
        let name = name.to_ascii_lowercase();
        if GOLDEN_HEADERS.contains(&name.as_str()) {
            let value = if name == "content-type" {
                value.to_ascii_lowercase().replace(' ', "")
            } else {
                value.clone()
            };
            kept.insert(name, serde_json::Value::String(value));
        }
    }
    let text = String::from_utf8_lossy(body).into_owned();
    let mut body = serde_json::from_str::<serde_json::Value>(&text)
        .unwrap_or_else(|_| serde_json::json!({ "text": text }));
    golden_incident(&mut body);
    for pointer in &case.varies {
        golden_vary(&mut body, pointer);
    }
    golden_sort(case, &mut body);
    serde_json::json!({"status": status, "headers": kept, "body": body})
}

/// OpenEMR's patient faults this server does not copy (`AP6.45`), taken out
/// of a recorded answer before it is compared: an address or previous name
/// listed again, and a suffix found inside a surname.
fn golden_corrected(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Array(items) => items.iter_mut().for_each(golden_corrected),
        serde_json::Value::Object(map) => {
            for (key, member) in map.iter_mut() {
                let listed = ["addresses", "address", "previous_names", "name"];
                if let (true, Some(items)) = (listed.contains(&key.as_str()), member.as_array_mut())
                {
                    let mut kept: Vec<serde_json::Value> = Vec::new();
                    items.retain(|item| {
                        let new = !kept.contains(item);
                        kept.push(item.clone());
                        new
                    });
                }
                golden_corrected(member);
            }
            for surname in ["lname", "family"] {
                golden_suffix(map, surname);
            }
        }
        _ => {}
    }
}

/// A suffix taken from within the surname is not one: the record has `null`,
/// the FHIR name none.
fn golden_suffix(map: &mut serde_json::Map<String, serde_json::Value>, surname: &str) {
    let Some(name) = map.get(surname).and_then(serde_json::Value::as_str) else {
        return;
    };
    let found = match map.get("suffix") {
        Some(serde_json::Value::Array(all)) => all.first().and_then(serde_json::Value::as_str),
        other => other.and_then(serde_json::Value::as_str),
    };
    // Only the surnames of the fixtures that OpenEMR misreads.
    if (name, found) != ("Ivanova", Some("IV")) {
        return;
    }
    if surname == "family" {
        map.remove("suffix");
    } else {
        map.insert("suffix".to_owned(), serde_json::Value::Null);
    }
}

/// Take out of each answer the members only the other's OpenEMR has
/// (`newer`, `later`), then sort again, as their loss may move elements.
fn golden_set_aside(
    case: &GoldenCase,
    expected: &mut serde_json::Value,
    actual: &mut serde_json::Value,
) {
    for pointer in &case.newer {
        golden_omit(&mut actual["body"], pointer);
    }
    for pointer in &case.later {
        golden_omit(&mut expected["body"], pointer);
    }
    golden_corrected(&mut expected["body"]);
    golden_sort(case, &mut expected["body"]);
    golden_sort(case, &mut actual["body"]);
}

/// Sort the arrays whose order neither side promises.
fn golden_sort(case: &GoldenCase, body: &mut serde_json::Value) {
    for pointer in &case.unordered {
        if let Some(serde_json::Value::Array(items)) = body.pointer_mut(pointer) {
            items.sort_by_cached_key(golden_canonical);
        }
    }
}

/// A value as text with each object's members in name order, so that two
/// answers sort alike whatever order their members came in.
fn golden_canonical(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut members: Vec<(&String, String)> =
                map.iter().map(|(k, v)| (k, golden_canonical(v))).collect();
            members.sort();
            let inner: Vec<String> = members
                .into_iter()
                .map(|(k, v)| format!("{}:{v}", serde_json::Value::String(k.clone())))
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        serde_json::Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(golden_canonical).collect();
            format!("[{}]", inner.join(","))
        }
        other => other.to_string(),
    }
}

/// Take out the member at the JSON pointer `pointer`; a segment `*`
/// stands for every element of an array.
fn golden_omit(value: &mut serde_json::Value, pointer: &str) {
    if let Some((head, rest)) = pointer.split_once("/*") {
        let target = if head.is_empty() {
            Some(value)
        } else {
            value.pointer_mut(head)
        };
        if let Some(serde_json::Value::Array(items)) = target {
            for item in items {
                golden_omit(item, rest);
            }
        }
    } else if let Some((parent, key)) = pointer.rsplit_once('/') {
        let target = if parent.is_empty() {
            Some(value)
        } else {
            value.pointer_mut(parent)
        };
        if let Some(serde_json::Value::Object(map)) = target {
            map.shift_remove(key);
        }
    }
}

/// Replace the random incident number of a FHIR write's failure
/// (`(incident 0123456789ab)`, `FH7.220`) with `<varies>`.
fn golden_incident(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => {
            let mark = "(incident ";
            if let Some(at) = text.find(mark) {
                let start = at + mark.len();
                let digits = text[start..]
                    .bytes()
                    .take_while(u8::is_ascii_hexdigit)
                    .count();
                if digits == 12 && text[start + digits..].starts_with(')') {
                    text.replace_range(start..start + digits, "<varies>");
                }
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(golden_incident),
        serde_json::Value::Object(map) => map.values_mut().for_each(golden_incident),
        _ => {}
    }
}

/// Replace the member at the JSON pointer `pointer` with `"<varies>"`; a
/// segment `*` stands for every element of an array.
fn golden_vary(value: &mut serde_json::Value, pointer: &str) {
    match pointer.split_once("/*") {
        Some((head, rest)) => {
            let target = if head.is_empty() {
                Some(value)
            } else {
                value.pointer_mut(head)
            };
            if let Some(serde_json::Value::Array(items)) = target {
                for item in items {
                    golden_vary(item, rest);
                }
            }
        }
        None => {
            if let Some(member) = value.pointer_mut(pointer) {
                *member = serde_json::Value::String("<varies>".into());
            }
        }
    }
}

/// `path` with each `{uuid:<table>}` replaced by the uuid of the table's
/// first row, `{uuid:<table>:<id>}` by that of the row `id`, and
/// `{UUID:…}` by the same in capitals. `uuid_of` gets `<table>` or
/// `<table>:<id>`.
fn golden_path(path: &str, mut uuid_of: impl FnMut(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('{') {
        let end = rest[start..].find('}').expect("closing brace") + start;
        let (kind, row) = rest[start + 1..end].split_once(':').expect("{uuid:table}");
        let uuid = uuid_of(row);
        out.push_str(&rest[..start]);
        out.push_str(&if kind == "UUID" {
            uuid.to_ascii_uppercase()
        } else {
            uuid
        });
        rest = &rest[end + 1..];
    }
    out + rest
}

/// The golden fixtures (`golden/fixtures.sql`), shared with the recorder.
const GOLDEN_FIXTURES: &str = include_str!("../../../golden/fixtures.sql");

/// The rows golden paths name, for [`golden_path`].
const GOLDEN_ROWS: [&str; 6] = [
    "facility",
    "facility:9701",
    "users:9601",
    "users:9602",
    "users:9603",
    "users:9604",
];

/// The documents' files under `site`, as `golden/configure.sh` writes them.
fn golden_files(site: &std::path::Path) {
    let documents = site.join("documents");
    for (pid, id) in [
        (9801, 9801),
        (9801, 9802),
        (9801, 9803),
        (9801, 9806),
        (9801, 9807),
        (9801, 9808),
        (9802, 9805),
    ] {
        let dir = documents.join(pid.to_string());
        std::fs::create_dir_all(&dir).expect("documents dir");
        let contents = if id == 9802 {
            "%PDF-1.4 synthetic\n".to_owned()
        } else {
            format!("Synthetic file {id}\n")
        };
        std::fs::write(dir.join(format!("gold-{id}")), contents).expect("document file");
    }
}

/// The patient fixtures' uuids and address uses, as `golden/configure.sh`
/// sets them in OpenEMR.
const GOLDEN_PATIENT_UUIDS: &str = "\
    UPDATE patient_data SET uuid = ('00000000-0000-4000-8000-' || lpad(pid::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    UPDATE patient_history SET uuid = ('00000000-0000-4000-9000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    UPDATE issue_encounter SET uuid = ('00000000-0000-4100-8000-' || lpad(id::text, 12, '0'))::uuid \
      WHERE pid BETWEEN 9801 AND 9809; \
    UPDATE form_encounter SET uuid = ('00000000-0000-4000-a000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    SELECT setval(pg_get_serial_sequence('form_encounter', 'id'), (SELECT max(id) FROM form_encounter)); \
    SELECT setval(pg_get_serial_sequence('forms', 'id'), (SELECT max(id) FROM forms)); \
    SELECT setval(pg_get_serial_sequence('form_soap', 'id'), (SELECT max(id) FROM form_soap)); \
    DELETE FROM uuid_mapping WHERE resource = 'Location' AND (\"table\" IN ('facility', 'users') \
      OR target_uuid IN ('00000000-0000-4000-8000-000000009801', '00000000-0000-4000-8000-000000009803')); \
    INSERT INTO uuid_mapping (uuid, resource, \"table\", target_uuid) VALUES \
    ('00000000-0000-4500-8000-000000009801', 'Location', 'patient_data', '00000000-0000-4000-8000-000000009801'), \
    ('00000000-0000-4500-8000-000000009803', 'Location', 'patient_data', '00000000-0000-4000-8000-000000009803'); \
    UPDATE person SET uuid = ('00000000-0000-4700-8000-' || lpad(id::text, 12, '0'))::uuid \
      WHERE id BETWEEN 9801 AND 9809; \
    UPDATE contact_telecom SET \"system\" = CASE id WHEN 9803 THEN 'email' ELSE 'phone' END, \
      \"use\" = CASE id WHEN 9802 THEN 'mobile' ELSE 'home' END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE contact_address SET \"use\" = 'home' WHERE id IN (9807, 9808); \
    UPDATE care_teams SET uuid = ('00000000-0000-4600-8000-' || lpad(id::text, 12, '0'))::uuid \
      WHERE id BETWEEN 9801 AND 9809; \
    UPDATE care_teams SET date_updated = CASE id WHEN 9801 THEN TIMESTAMP '2025-07-01 09:00:00' \
      ELSE TIMESTAMP '2025-07-02 09:00:00' END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE form_care_plan SET \"user\" = CASE WHEN id IN (9871, 9873) THEN 'gold_prac' ELSE '' END \
      WHERE id IN (9871, 9872, 9873, 9874); \
    UPDATE history_data SET uuid = ('00000000-0000-4300-8000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    DELETE FROM uuid_mapping WHERE \"table\" = 'history_data' AND target_uuid::text LIKE '00000000-0000-4300-8000-%'; \
    INSERT INTO uuid_mapping (uuid, resource, resource_path, \"table\", target_uuid, created) VALUES \
    ('00000000-0000-4400-8000-000000098010', 'Observation', 'category=social-history&code=72166-2', 'history_data', '00000000-0000-4300-8000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098011', 'Observation', 'category=social-history&code=401201003', 'history_data', '00000000-0000-4300-8000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098020', 'Observation', 'category=social-history&code=72166-2', 'history_data', '00000000-0000-4300-8000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098021', 'Observation', 'category=social-history&code=401201003', 'history_data', '00000000-0000-4300-8000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098030', 'Observation', 'category=social-history&code=72166-2', 'history_data', '00000000-0000-4300-8000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098031', 'Observation', 'category=social-history&code=401201003', 'history_data', '00000000-0000-4300-8000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098050', 'Observation', 'category=social-history&code=72166-2', 'history_data', '00000000-0000-4300-8000-000000009805', LOCALTIMESTAMP), \
    ('00000000-0000-4400-8000-000000098051', 'Observation', 'category=social-history&code=401201003', 'history_data', '00000000-0000-4300-8000-000000009805', LOCALTIMESTAMP); \
    UPDATE form_vitals SET uuid = ('00000000-0000-4000-b000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    DELETE FROM uuid_mapping WHERE \"table\" = 'form_vitals' AND target_uuid::text LIKE '00000000-0000-4000-b000-%'; \
    INSERT INTO uuid_mapping (uuid, resource, resource_path, \"table\", target_uuid, created) VALUES \
    ('00000000-0000-4200-8000-000000980100', 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980101', 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980102', 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980103', 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980104', 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980105', 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980106', 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980107', 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980108', 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980109', 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980110', 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980111', 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980112', 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980113', 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980114', 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', '00000000-0000-4000-b000-000000009801', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980200', 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980201', 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980202', 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980203', 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980204', 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980205', 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980206', 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980207', 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980208', 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980209', 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980210', 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980211', 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980212', 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980213', 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980214', 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', '00000000-0000-4000-b000-000000009802', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980300', 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980301', 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980302', 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980303', 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980304', 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980305', 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980306', 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980307', 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980308', 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980309', 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980310', 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980311', 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980312', 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980313', 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980314', 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', '00000000-0000-4000-b000-000000009803', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980400', 'Observation', 'category=vital-signs&code=85353-1', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980401', 'Observation', 'category=vital-signs&code=9279-1', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980402', 'Observation', 'category=vital-signs&code=8867-4', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980403', 'Observation', 'category=vital-signs&code=2708-6', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980404', 'Observation', 'category=vital-signs&code=59408-5', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980405', 'Observation', 'category=vital-signs&code=8310-5', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980406', 'Observation', 'category=vital-signs&code=8327-9', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980407', 'Observation', 'category=vital-signs&code=8302-2', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980408', 'Observation', 'category=vital-signs&code=9843-4', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980409', 'Observation', 'category=vital-signs&code=29463-7', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980410', 'Observation', 'category=vital-signs&code=39156-5', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980411', 'Observation', 'category=vital-signs&code=85354-9', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980412', 'Observation', 'category=vital-signs&code=8289-1', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980413', 'Observation', 'category=vital-signs&code=59576-9', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP), \
    ('00000000-0000-4200-8000-000000980414', 'Observation', 'category=vital-signs&code=77606-2', 'form_vitals', '00000000-0000-4000-b000-000000009804', LOCALTIMESTAMP); \
    SELECT setval(pg_get_serial_sequence('form_vitals', 'id'), (SELECT max(id) FROM form_vitals)); \
    SELECT setval(pg_get_serial_sequence('form_vital_details', 'id'), (SELECT max(id) FROM form_vital_details)); \
    UPDATE lists SET uuid = ('00000000-0000-4000-c000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE pid BETWEEN 9801 AND 9809; \
    UPDATE lists SET \"user\" = 'gold_prac' WHERE id = 9801; \
    UPDATE lists SET \"user\" = 'nobody' WHERE id = 9804; \
    UPDATE lists SET \"user\" = 'gold_prac' WHERE id = 9805; \
    UPDATE lists SET \"user\" = '' WHERE id = 9807; \
    UPDATE lists SET reaction = 'nausea' WHERE id = 9803; \
    UPDATE immunizations SET uuid = ('00000000-0000-4000-e000-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9899; \
    UPDATE drugs SET uuid = ('00000000-0000-4000-f000-' || lpad(drug_id::text, 12, '0'))::uuid \
     WHERE drug_id BETWEEN 9801 AND 9899; \
    UPDATE drugs SET last_updated = date_created + interval '5 minutes' WHERE drug_id BETWEEN 9801 AND 9899; \
    UPDATE users SET uuid = '00000000-0000-4001-8900-000000009601' WHERE id = 9601; \
    UPDATE drug_sales SET uuid = ('00000000-0000-4000-f100-' || lpad(sale_id::text, 12, '0'))::uuid \
     WHERE sale_id BETWEEN 9790 AND 9809; \
    UPDATE drug_sales SET \"user\" = CASE WHEN sale_id = 9792 THEN 'nobody' ELSE 'gold_prac' END \
     WHERE sale_id IN (9791, 9792, 9793); \
    UPDATE facility_user_ids SET uuid = ('00000000-0000-4000-f200-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9809; \
    UPDATE facility_user_ids SET last_updated = CASE id WHEN 9802 THEN TIMESTAMP '2025-01-03 11:00:00' \
     ELSE date_created END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE task SET uuid = ('00000000-0000-4000-f300-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9809; \
    UPDATE task SET focus_uuid = '00000000-0000-4999-8000-000000009801' WHERE id = 9801; \
    UPDATE task SET owner_uuid = '00000000-0000-4001-8900-000000009601', \
      requester_uuid = '00000000-0000-4001-8900-000000009601' WHERE id = 9801; \
    UPDATE task SET part_of_uuid = '00000000-0000-4000-f300-000000009801' WHERE id = 9802; \
    UPDATE task_input SET value_uuid = '00000000-0000-4999-8000-000000009801' WHERE id = 9801; \
    UPDATE task SET last_modified = CASE id WHEN 9801 THEN TIMESTAMP '2025-03-02 10:00:00' \
      ELSE authored_on END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE questionnaire_repository SET uuid = ('00000000-0000-4000-f400-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9809; \
    UPDATE questionnaire_repository SET modified_date = CASE id WHEN 9801 THEN TIMESTAMP '2025-04-02 09:00:00' \
      ELSE created_date END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE questionnaire_response SET uuid = ('00000000-0000-4000-f500-' || lpad(id::text, 12, '0'))::uuid \
     WHERE id BETWEEN 9801 AND 9809; \
    UPDATE questionnaire_response SET last_updated = CASE id WHEN 9801 THEN TIMESTAMP '2025-05-01 10:30:00' \
      ELSE create_time END WHERE id BETWEEN 9801 AND 9809; \
    DELETE FROM uuid_mapping WHERE resource = 'Group' AND target_uuid = '00000000-0000-4001-8900-000000009601'; \
    INSERT INTO uuid_mapping (uuid, resource, \"table\", target_uuid, created) VALUES \
     ('00000000-0000-4508-8000-000000009601', 'Group', 'users', '00000000-0000-4001-8900-000000009601', \
      '2025-01-02 10:00:00'); \
    UPDATE prescriptions SET uuid = ('00000000-0000-4001-8000-' || lpad(id::text, 12, '0'))::uuid WHERE id > 9800; \
    UPDATE prescriptions SET \"interval\" = 1 WHERE id = 9803; \
    UPDATE procedure_order SET uuid = ('00000000-0000-4002-8000-' || lpad(procedure_order_id::text, 12, '0'))::uuid \
        WHERE procedure_order_id > 9800; \
    UPDATE procedure_report SET uuid = ('00000000-0000-4002-9000-' || lpad(procedure_report_id::text, 12, '0'))::uuid \
        WHERE procedure_report_id > 9800; \
    UPDATE procedure_result SET uuid = ('00000000-0000-4002-a000-' || lpad(procedure_result_id::text, 12, '0'))::uuid \
        WHERE procedure_result_id > 9800; \
    UPDATE procedure_specimen SET uuid = ('00000000-0000-4002-c000-' || lpad(procedure_specimen_id::text, 12, '0'))::uuid \
        WHERE procedure_specimen_id BETWEEN 9801 AND 9809; \
    UPDATE procedure_specimen SET updated_at = TIMESTAMP '2025-06-10 10:00:00' \
        WHERE procedure_specimen_id BETWEEN 9801 AND 9809; \
    UPDATE form_clinical_notes SET uuid = ('00000000-0000-4002-e000-' || lpad(id::text, 12, '0'))::uuid, \
        \"user\" = CASE WHEN id IN (9801, 9804) THEN 'gold_prac' ELSE 'nobody' END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE form_clinical_notes SET last_updated = date + TIME '10:00:00' \
        WHERE id BETWEEN 9801 AND 9809; \
    UPDATE documents SET uuid = ('00000000-0000-4002-f000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id BETWEEN 9786 AND 9809; \
    UPDATE form_observation SET uuid = ('00000000-0000-4003-8000-' || lpad(id::text, 12, '0'))::uuid, \
        \"user\" = CASE id WHEN 9804 THEN '' ELSE 'gold_prac' END WHERE id BETWEEN 9801 AND 9809; \
    UPDATE patient_treatment_intervention_preferences \
        SET uuid = ('00000000-0000-4003-9000-' || lpad(id::text, 12, '0'))::uuid WHERE id BETWEEN 9801 AND 9809; \
    UPDATE patient_care_experience_preferences \
        SET uuid = ('00000000-0000-4003-a000-' || lpad(id::text, 12, '0'))::uuid WHERE id BETWEEN 9801 AND 9809; \
    UPDATE form_history_sdoh SET uuid = ('00000000-0000-4003-d000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id BETWEEN 9801 AND 9809; \
    UPDATE form_history_sdoh SET updated_at = CASE id WHEN 9801 THEN TIMESTAMP '2025-11-02 09:00:00' \
        ELSE TIMESTAMP '2025-11-03 09:00:00' END WHERE id BETWEEN 9801 AND 9809; \
    DELETE FROM uuid_registry WHERE uuid IN (SELECT uuid FROM uuid_mapping WHERE \"table\" = 'form_history_sdoh'); \
    DELETE FROM uuid_mapping WHERE \"table\" = 'form_history_sdoh'; \
    INSERT INTO uuid_mapping (uuid, resource, resource_path, \"table\", target_uuid, created) VALUES \
      ('00000000-0000-4003-e000-000000009801', 'Observation', 'category=social-history&code=82810-3', 'form_history_sdoh', '00000000-0000-4003-d000-000000009801', CURRENT_TIMESTAMP(0)), \
      ('00000000-0000-4003-e000-000000009802', 'Observation', 'category=social-history&code=86645-9', 'form_history_sdoh', '00000000-0000-4003-d000-000000009801', CURRENT_TIMESTAMP(0)), \
      ('00000000-0000-4003-e000-000000009803', 'Observation', 'category=social-history&code=82810-3', 'form_history_sdoh', '00000000-0000-4003-d000-000000009802', CURRENT_TIMESTAMP(0)); \
    UPDATE procedure_providers SET uuid = ('00000000-0000-4002-b000-' || lpad(ppid::text, 12, '0'))::uuid \
        WHERE ppid > 9800; \
    UPDATE procedure_result SET \"range\" = '70-99' WHERE procedure_result_id = 9801; \
    UPDATE insurance_companies SET uuid = ('00000000-0000-4003-8000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id > 9850; \
    UPDATE employer_data SET uuid = ('00000000-0000-4004-8000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id > 9800; \
    UPDATE insurance_data SET uuid = ('00000000-0000-4005-8000-' || lpad(id::text, 12, '0'))::uuid \
        WHERE id > 9700; \
    SELECT setval(pg_get_serial_sequence('insurance_data', 'id'), (SELECT max(id) FROM insurance_data)); \
    SELECT setval(pg_get_serial_sequence('pnotes', 'id'), (SELECT max(id) FROM pnotes)); \
    SELECT setval(pg_get_serial_sequence('transactions', 'id'), (SELECT max(id) FROM transactions)); \
    UPDATE transactions SET uuid = ('00000000-0000-4002-d000-' || lpad(id::text, 12, '0'))::uuid \
      WHERE id IN (9801, 9802, 9803); \
    UPDATE insurance_companies SET last_updated = date_created + interval '5 minutes' \
        WHERE id > 9850; \
    SELECT setval(pg_get_serial_sequence('prescriptions', 'id'), (SELECT max(id) FROM prescriptions)); \
    UPDATE openemr_postcalendar_events SET uuid = ('00000000-0000-4000-d000-' || lpad(pc_eid::text, 12, '0'))::uuid \
     WHERE pc_eid BETWEEN 9801 AND 9899; \
    SELECT setval(pg_get_serial_sequence('openemr_postcalendar_events', 'pc_eid'), (SELECT max(pc_eid) FROM openemr_postcalendar_events)); \
    UPDATE lists SET modifydate = \"date\" + interval '5 minutes' WHERE pid BETWEEN 9801 AND 9809; \
    SELECT setval(pg_get_serial_sequence('lists', 'id'), (SELECT max(id) FROM lists)); \
    UPDATE contact_address SET \"use\" = 'old' WHERE id = 9801; \
    UPDATE contact_address SET \"use\" = 'home' WHERE id IN (9802, 9803, 9804); \
    SELECT setval(pg_get_serial_sequence('patient_data', 'id'), (SELECT max(id) FROM patient_data));";

/// Load the fixtures and assign the missing UUIDs as OpenEMR does.
async fn golden_uuids(pool: &sqlx::PgPool) -> std::collections::HashMap<String, String> {
    use openemr_db::records::{Table, fill_missing_uuids};
    sqlx::raw_sql(GOLDEN_FIXTURES)
        .execute(pool)
        .await
        .expect("fixtures");
    sqlx::raw_sql(GOLDEN_PATIENT_UUIDS)
        .execute(pool)
        .await
        .expect("patient uuids");
    let mut conn = pool.acquire().await.expect("conn");
    for table in [Table::Facility, Table::Users] {
        fill_missing_uuids(&mut conn, table).await.expect("uuids");
    }
    let mut uuids = std::collections::HashMap::new();
    for row in GOLDEN_ROWS {
        let uuid: String = match row.split_once(':') {
            None => {
                sqlx::query_scalar("SELECT uuid::text FROM facility ORDER BY id LIMIT 1")
                    .fetch_one(&mut *conn)
                    .await
            }
            Some(("facility", id)) => {
                sqlx::query_scalar("SELECT uuid::text FROM facility WHERE id = $1")
                    .bind(id.parse::<i32>().expect("id"))
                    .fetch_one(&mut *conn)
                    .await
            }
            Some((_, id)) => {
                sqlx::query_scalar("SELECT uuid::text FROM users WHERE id = $1")
                    .bind(id.parse::<i64>().expect("id"))
                    .fetch_one(&mut *conn)
                    .await
            }
        }
        .expect("uuid");
        uuids.insert(row.to_owned(), uuid);
    }
    uuids
}

/// The uuid OpenEMR's database gives the row `row` (`<table>:<id>`), by
/// `golden/uuid.sh`.
fn golden_oracle_uuid(row: &str) -> String {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/uuid.sh");
    let out = std::process::Command::new(script)
        .args(row.split(':'))
        .output()
        .expect("golden/uuid.sh");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("uuid")
        .trim()
        .to_owned()
}

/// A JSON body with its `{uuid:<table>:<id>}` rows named as
/// [`golden_path`] names them.
fn golden_json(case: &GoldenCase, body: Vec<u8>, uuid_of: impl FnMut(&str) -> String) -> Vec<u8> {
    let mut uuid_of = uuid_of;
    if case.json.is_none() {
        return body;
    }
    let text = String::from_utf8_lossy(&body);
    let mut out = String::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find("{uuid:") {
        let end = rest[start..].find('}').expect("closing brace") + start;
        out.push_str(&rest[..start]);
        out.push_str(&uuid_of(&rest[start + 6..end]));
        rest = &rest[end + 1..];
    }
    (out + rest).into_bytes()
}

fn golden_request(case: &GoldenCase) -> (Vec<(String, String)>, Vec<u8>) {
    let (content, body) = golden_body(case);
    let mut headers: Vec<(String, String)> = content
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    headers.extend(case.headers.iter().map(|(k, v)| (k.clone(), v.clone())));
    (headers, body)
}

fn golden_body(case: &GoldenCase) -> (Vec<(&'static str, String)>, Vec<u8>) {
    if let Some(upload) = &case.upload {
        return golden_multipart(upload);
    }
    match (&case.form, &case.json) {
        (Some(form), _) => (
            vec![(
                "content-type",
                "application/x-www-form-urlencoded".to_owned(),
            )],
            form.clone().into_bytes(),
        ),
        (None, Some(json)) => (
            vec![("content-type", "application/json".to_owned())],
            json.to_string().into_bytes(),
        ),
        (None, None) => case.raw_json.as_ref().map_or_else(
            || (Vec::new(), Vec::new()),
            |raw| {
                (
                    vec![("content-type", "application/json".to_owned())],
                    raw.clone().into_bytes(),
                )
            },
        ),
    }
}

/// W0.46. The pinned image cannot issue the full suite's scope (W-09).
/// Only the recorder selects a group. Replay always uses `golden_cases()`.
fn recording_cases(group: Option<&str>) -> Vec<GoldenCase> {
    let mut cases = golden_cases();
    match group {
        None => {}
        Some("issue-types") => cases.retain(|case| case.name.contains("-mixed-type-")),
        Some("service-requests") => {
            cases.retain(|case| case.name.starts_with("api-fhir-service-request-search-"));
        }
        Some("reference-types") => cases.retain(|case| case.name.contains("-search-typed-")),
        Some(_) => panic!("unknown OPENEMR_GOLDEN_GROUP"),
    }
    assert!(!cases.is_empty(), "no golden cases selected");
    cases
}

#[test]
fn issue_type_recording_keeps_the_write_sequence_isolated() {
    let cases = recording_cases(Some("issue-types"));
    assert_eq!(cases.len(), 11);
    assert_eq!(cases[0].name, "api-fhir-condition-mixed-type-put");
    for (kind, sequence) in ["problem", "allergy"].into_iter().zip(cases[1..].chunks(5)) {
        for (case, stage) in
            sequence
                .iter()
                .zip(["before", "put", "after-put", "delete", "after-delete"])
        {
            assert_eq!(case.name, format!("api-{kind}-mixed-type-{stage}"));
        }
    }
}

#[test]
#[should_panic(expected = "unknown OPENEMR_GOLDEN_GROUP")]
fn unknown_recording_group_cannot_select_the_full_suite() {
    recording_cases(Some("unknown"));
}

/// Load the fixtures into the golden OpenEMR again (the write cases
/// change them), and get its staff token when a case needs one.
fn golden_recorder_setup(cases: &[GoldenCase]) -> Option<String> {
    // The fixtures again, as the write cases change them.
    let configure = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/configure.sh");
    let out = std::process::Command::new(configure)
        .output()
        .expect("golden/configure.sh");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    cases.iter().any(|c| c.auth.is_some()).then(|| {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/token.sh");
        let out = std::process::Command::new(script)
            .output()
            .expect("golden/token.sh");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout)
            .expect("token")
            .trim()
            .to_owned()
    })
}

/// Record each case against PHP OpenEMR at `OPENEMR_GOLDEN_URL`
/// (`golden/compose.yaml`), writing `<name>.json`.
#[tokio::test]
#[ignore = "needs OPENEMR_GOLDEN_URL, the golden OpenEMR"]
async fn golden_record() {
    use http_body_util::BodyExt as _;
    let url = std::env::var("OPENEMR_GOLDEN_URL").expect("recording requires the PHP oracle");
    let authority = url
        .strip_prefix("http://")
        .expect("an http:// URL")
        .trim_end_matches('/')
        .to_owned();
    let group = std::env::var_os("OPENEMR_GOLDEN_GROUP");
    let cases = recording_cases(group.as_ref().map(|s| s.to_str().expect("group name")));
    let staff = golden_recorder_setup(&cases);
    for case in cases {
        let stream = tokio::net::TcpStream::connect(&authority)
            .await
            .expect("connect");
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(stream))
                .await
                .expect("handshake");
        tokio::spawn(connection);
        let (headers, body) = golden_request(&case);
        let body = golden_json(&case, body, golden_oracle_uuid);
        let path = golden_path(&case.path, golden_oracle_uuid);
        let mut request = hyper::Request::builder()
            .method(case.method.as_str())
            .uri(&path)
            .header("host", &authority);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if let (Some(_), Some(token)) = (&case.auth, &staff) {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let response = sender
            .send_request(
                request
                    .body(http_body_util::Full::new(axum::body::Bytes::from(body)))
                    .expect("request"),
            )
            .await
            .expect("response");
        let status = response.status().as_u16();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    v.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let answer = golden_answer(&case, status, &headers, &body);
        std::fs::write(
            format!("{}/{}.json", case.dir, case.name),
            serde_json::to_string_pretty(&answer).expect("json") + "\n",
        )
        .expect("write");
    }
}

/// Every suite's documented differences, merged by case name.
fn golden_documented() -> serde_json::Value {
    let mut documented = serde_json::Map::new();
    for suite in GOLDEN_SUITES {
        let text = std::fs::read_to_string(format!("{GOLDEN_ROOT}/{suite}/differences.json"))
            .unwrap_or_else(|_| "{}".into());
        let serde_json::Value::Object(map) = serde_json::from_str(&text).expect("differences")
        else {
            panic!("differences.json is an object");
        };
        for (name, list) in map {
            let entry = documented
                .entry(name)
                .or_insert_with(|| serde_json::json!([]));
            if let (Some(all), Some(more)) = (entry.as_array_mut(), list.as_array()) {
                all.extend(more.iter().cloned());
            }
        }
    }
    serde_json::Value::Object(documented)
}

/// The replay's staff token (`auth: "staff"`): the test user, made an
/// administrator as `golden/token.sh`'s user is, by the password grant.
async fn golden_staff(live: &Live) -> (String, String) {
    // The password grant is on only while the staff token is made, as
    // golden/token.sh does, so the discovery cases see it off.
    login_fixture(&live.pool).await;
    // An administrator, as golden/token.sh's user is (lists/default, AP6.28).
    exec(
        &live.pool,
        "INSERT INTO gacl_groups_aro_map (group_id, aro_id) SELECT id, 9450 FROM gacl_aro_groups WHERE value = $1",
        "admin",
    )
    .await;
    let (staff_client, staff) = api_token(live, GOLDEN_STAFF_SCOPE).await;
    sqlx::query("UPDATE globals SET gl_value = '0' WHERE gl_name = 'oauth_password_grant'")
        .execute(&live.pool)
        .await
        .expect("grant off");
    (staff_client, staff)
}

/// `AP6.95`: an upload larger than the 2 MiB a body is otherwise allowed
/// reaches the route.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn a_large_document_is_taken() {
    let live = Live::begin(&[("rest_api", "1"), ("oauth_password_grant", "1")]).await;
    let (staff_client, staff) = golden_staff(&live).await;
    golden_uuids(&live.pool).await;
    let upload = GoldenUpload {
        field: "document".to_owned(),
        name: "large.txt".to_owned(),
        content: "synthetic ".repeat(400_000),
    };
    let (headers, body) = golden_multipart(&upload);
    let request = Request::post("/apis/default/api/patient/9801/document?path=/ccd")
        .header(headers[0].0, &headers[0].1)
        .header("authorization", format!("Bearer {staff}"))
        .body(Body::from(body))
        .expect("request");
    let response = live.app.clone().oneshot(request).await.expect("response");
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    // Any other route keeps the service's limit.
    let request = Request::post("/apis/default/api/facility")
        .header("authorization", format!("Bearer {staff}"))
        .body(Body::from(vec![b' '; 4 << 20]))
        .expect("request");
    let other = live.app.clone().oneshot(request).await.expect("response");
    forget_staff(&live.pool, &staff_client).await;
    assert_eq!((status, body.as_ref()), (200, &b"true"[..]));
    assert_eq!(other.status().as_u16(), 413);
}

/// AP6.94, FH7.138, AU5.18. A large file stays a stream through the
/// audit middleware on both routes. A collected body emits one large frame.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn large_downloads_are_streamed() {
    use http_body_util::BodyExt as _;
    const SIZE: u64 = 64 << 20;
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
        ("api_log_option", "2"),
    ])
    .await;
    let (client, staff) = golden_staff(&live).await;
    golden_uuids(&live.pool).await;
    golden_files(live.site.path());
    std::fs::File::create(live.site.path().join("documents/9801/gold-9801"))
        .expect("file")
        .set_len(SIZE)
        .expect("sparse synthetic file");
    for path in [
        "/apis/default/api/patient/9801/document/9801",
        "/apis/default/fhir/Binary/00000000-0000-4002-f000-000000009801",
    ] {
        let request = Request::get(path)
            .header("authorization", format!("Bearer {staff}"))
            .body(Body::empty())
            .expect("request");
        let response = live.app.clone().oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let mut body = response.into_body();
        let mut total = 0;
        while let Some(frame) = body.frame().await {
            if let Ok(bytes) = frame.expect("read").into_data() {
                assert!(bytes.len() <= 1 << 20, "buffered {path}");
                total += bytes.len() as u64;
            }
        }
        assert_eq!(total, SIZE, "{path}");
    }
    forget_staff(&live.pool, &client).await;
}

/// `AP6.137`: an upload refused at the commit is a "Server Error" and leaves
/// neither row nor file; the next one leaves both.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn an_upload_refused_at_the_commit_leaves_no_file() {
    const GONE: &str = "DROP TRIGGER IF EXISTS zz_refuse_late ON documents; \
                        DROP FUNCTION IF EXISTS zz_refuse_late();";
    const REFUSE: &str = "CREATE FUNCTION zz_refuse_late() RETURNS trigger LANGUAGE plpgsql \
         AS $$ BEGIN RAISE EXCEPTION 'synthetic'; END $$; \
         CREATE CONSTRAINT TRIGGER zz_refuse_late AFTER INSERT ON documents \
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW \
         WHEN (NEW.name = 'zz-late.txt') EXECUTE FUNCTION zz_refuse_late();";
    let live = Live::begin(&[("rest_api", "1"), ("oauth_password_grant", "1")]).await;
    let (staff_client, staff) = golden_staff(&live).await;
    golden_uuids(&live.pool).await;
    for sql in [GONE, REFUSE] {
        sqlx::raw_sql(sql).execute(&live.pool).await.expect("late");
    }
    let mut seen = Vec::new();
    for name in ["zz-late.txt", "zz-kept.txt"] {
        let (headers, body) = golden_multipart(&GoldenUpload {
            field: "document".to_owned(),
            name: name.to_owned(),
            content: "synthetic".to_owned(),
        });
        let request = Request::post("/apis/default/api/patient/9801/document?path=/ccd")
            .header(headers[0].0, &headers[0].1)
            .header("authorization", format!("Bearer {staff}"))
            .body(Body::from(body))
            .expect("request");
        let (status, _, _) = send(&live.app, request).await;
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM documents WHERE name = $1")
            .bind(name)
            .fetch_one(&live.pool)
            .await
            .expect("rows");
        let files = std::fs::read_dir(live.site.path().join("documents/9801"))
            .expect("the file was written")
            .count();
        seen.push((status.as_u16(), rows, files));
    }
    sqlx::raw_sql(GONE).execute(&live.pool).await.expect("gone");
    forget_staff(&live.pool, &staff_client).await;
    assert_eq!(seen, [(500, 0, 0), (200, 1, 1)]);
}

/// Match an exception exactly, except for explicitly named UUIDs at the
/// end of a reference. Within a response one label identifies one resource
/// and distinct labels must identify distinct resources (W0.12).
fn matches_exception(expected: &serde_json::Value, actual: &serde_json::Value) -> bool {
    use serde_json::Value;
    fn matches(
        expected: &Value,
        actual: &Value,
        ids: &mut std::collections::BTreeMap<String, uuid::Uuid>,
    ) -> bool {
        match (expected, actual) {
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(key, v)| b.get(key).is_some_and(|other| matches(v, other, ids)))
            }
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(v, other)| matches(v, other, ids))
            }
            (Value::String(a), Value::String(b)) if a.ends_with('>') && a.contains("/<uuid:") => {
                let Some((prefix, label)) = a.rsplit_once("/<uuid:") else {
                    return false;
                };
                let Some((path, value)) = b.rsplit_once('/') else {
                    return false;
                };
                let Ok(id) = uuid::Uuid::parse_str(value) else {
                    return false;
                };
                if prefix != path || id.is_nil() || id.to_string() != value {
                    return false;
                }
                if let Some(known) = ids.get(label) {
                    return id == *known;
                }
                if ids.values().any(|seen| *seen == id) {
                    return false;
                }
                ids.insert(label.to_owned(), id);
                true
            }
            _ => expected == actual,
        }
    }
    matches(expected, actual, &mut std::collections::BTreeMap::new())
}

#[test]
fn variable_ids_keep_their_reference_type_and_identity() {
    use serde_json::json;
    let a = "Observation/00000000-0000-4000-8000-000000000001";
    let b = "Observation/00000000-0000-4000-8000-000000000002";
    let rule = json!([
        "Observation/<uuid:a>",
        "Observation/<uuid:b>",
        "Observation/<uuid:a>"
    ]);
    assert!(matches_exception(&rule, &json!([a, b, a])), "W0.12");
    for bad in [
        json!([a, a, a]),
        json!([a, b, b]),
        json!([a, "Observation/missing", a]),
        json!([a, b.replace("Observation", "Patient"), a]),
    ] {
        assert!(!matches_exception(&rule, &bad), "{bad}");
    }
}

/// W0.12. An exception specifies the exact normalized response part.
/// Keep missing headers distinct from present ones, including empty strings.
fn compare_answer(
    name: &str,
    documented: &serde_json::Value,
    expected: &serde_json::Value,
    actual: &serde_json::Value,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut compare = |part: &str, oracle: &serde_json::Value, here: &serde_json::Value| {
        let exception = |key: &str| {
            documented[key]
                .as_array()?
                .iter()
                .find(|d| d["part"] == part)
        };
        let specific = exception(name);
        if oracle == here {
            if specific.is_none() {
                return;
            }
            errors.push(format!("{name} {part}: stale exception"));
        } else if let Some(rule) = specific.or_else(|| exception("*")) {
            if !rule
                .get("expected")
                .is_some_and(|wanted| matches_exception(wanted, here))
            {
                errors.push(format!(
                    "{name} {part}: expected {} / here {here}",
                    rule["expected"]
                ));
            }
        } else {
            errors.push(format!("{name} {part}: OpenEMR {oracle} / here {here}"));
        }
    };
    for part in ["status", "body"] {
        compare(part, &expected[part], &actual[part]);
    }
    for key in GOLDEN_HEADERS {
        compare(
            &format!("header:{key}"),
            &expected["headers"][key],
            &actual["headers"][key],
        );
    }
    errors
}

#[test]
fn documented_differences_reject_unrelated_answers() {
    let name = "api-practitioner-search-title";
    let rules = golden_documented();
    let oracle = serde_json::json!({"status":500,"body":"SQL error"});
    let mut actual = serde_json::json!({"headers":{"cache-control":"no-store"}});
    for rule in rules[name].as_array().expect("AP6.34") {
        actual[rule["part"].as_str().expect("part")] = rule["expected"].clone();
    }
    assert_eq!(actual["status"], 200);
    assert_eq!(
        compare_answer(name, &rules, &oracle, &actual),
        Vec::<String>::new()
    );
    for (part, wrong) in [
        ("status", serde_json::json!(404)),
        ("body", serde_json::json!({"error":"unrelated"})),
    ] {
        let mut changed = actual.clone();
        changed[part] = wrong;
        assert_eq!(
            compare_answer(name, &rules, &oracle, &changed).len(),
            1,
            "W0.12 {part}"
        );
    }
    assert_eq!(
        compare_answer(name, &rules, &actual, &actual).len(),
        2,
        "stale AP6.34 exceptions"
    );
}

#[test]
fn patient_put_compares_streets_and_ignores_generated_dates() {
    let case = golden_cases()
        .into_iter()
        .find(|c| c.name == "api-fhir-patient-put-same")
        .expect("case");
    let mut expected = golden_recorded(std::slice::from_ref(&case))
        .expect("recorded")
        .remove(0);
    let mut patient = expected["body"].clone();
    golden_corrected(&mut patient);
    patient["address"][0]["period"]["start"] = serde_json::json!("2026-12-27");
    let normalized = |body: &serde_json::Value| {
        golden_answer(&case, 200, &[], &serde_json::to_vec(body).expect("JSON"))
    };
    let mut actual = normalized(&patient);
    golden_set_aside(&case, &mut expected, &mut actual);
    assert_eq!(expected["body"], actual["body"], "AP6.45");
    patient["address"][0]["line"][0] = serde_json::json!("Changed street");
    let mut changed = normalized(&patient);
    golden_set_aside(&case, &mut expected, &mut changed);
    assert_ne!(expected["body"], changed["body"], "W0.12");
}

/// Empty response bodies cannot distinguish a successful update (AP6.67,
/// AP6.70) from a rolled-back FHIR refusal (FH7.223, AP6.132).
async fn check_issue_write(pool: &sqlx::PgPool, case: &str) {
    let (id, expected) = match case {
        "api-fhir-condition-mixed-type-put" => (9799_i64, "Synthetic mixed problem"),
        "api-problem-mixed-type-put" => (9799, "Changed synthetic title"),
        "api-allergy-mixed-type-put" => (9810, "Changed synthetic title"),
        _ => return,
    };
    let title: String = sqlx::query_scalar("SELECT title FROM lists WHERE id = $1 AND pid = 9801")
        .bind(id)
        .fetch_one(pool)
        .await
        .expect("synthetic issue");
    assert_eq!(title, expected, "{case}");
}

/// Replay each recorded case against this server: every difference MUST
/// be one `differences.json` documents, and each documented one MUST
/// still differ.
#[tokio::test]
#[ignore = "needs OPENEMR_TEST_DATABASE_URL"]
async fn golden_oauth_matches_openemr() {
    let cases = golden_cases();
    let recorded = golden_recorded(&cases).expect("recorded answers");
    let live = Live::begin(&[
        ("rest_api", "1"),
        ("rest_fhir_api", "1"),
        ("site_addr_oath", "https://emr.example"),
        ("oauth_password_grant", "1"),
    ])
    .await;
    let (staff_client, staff) = golden_staff(&live).await;
    let uuids = golden_uuids(&live.pool).await;
    golden_files(live.site.path());
    let documented = golden_documented();
    let mut unexplained = Vec::new();
    for (case, mut expected) in cases.into_iter().zip(recorded) {
        let (headers, body) = golden_request(&case);
        let body = golden_json(&case, body, |table| uuids[table].clone());
        let path = golden_path(&case.path, |table| uuids[table].clone());
        let mut request = Request::builder().method(case.method.as_str()).uri(&path);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if case.auth.is_some() {
            request = request.header("authorization", format!("Bearer {staff}"));
        }
        let response = live
            .app
            .clone()
            .oneshot(request.body(Body::from(body)).expect("request"))
            .await
            .expect("response");
        let status = response.status().as_u16();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    v.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let mut actual = golden_answer(&case, status, &headers, &body);
        check_issue_write(&live.pool, &case.name).await;
        golden_set_aside(&case, &mut expected, &mut actual);
        unexplained.extend(compare_answer(&case.name, &documented, &expected, &actual));
    }
    forget_staff(&live.pool, &staff_client).await;
    assert!(
        unexplained.is_empty(),
        "undocumented differences:\n{}",
        unexplained.join("\n")
    );
}
