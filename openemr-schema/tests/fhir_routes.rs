//! The FHIR API's route table (`fhir:FH7.1`, `FH7.2`) against OpenEMR's own
//! route file: the same routes, in the same order, with the access checks the
//! file itself shows.

const ROUTES: &str = include_str!("../upstream/_rest_routes_fhir_r4_us_core_3_1_0.inc.php");
const SPEC: &str = include_str!("../../spec/fhir/index.md");

const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// A route key at the start of a line, in either quote.
fn route_key(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("    ")?;
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let key = rest[1..].split(quote).next()?;
    let (method, path) = key.split_once(' ')?;
    (METHODS.contains(&method) && path.starts_with("/fhir/")).then_some((method, path))
}

/// The strings between quotes in `text`, an array's items joined with `,`.
fn arguments(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut in_array = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '[' => {
                in_array = true;
                out.push(String::new());
            }
            ']' => in_array = false,
            '"' | '\'' => {
                let word: String = chars.by_ref().take_while(|n| *n != c).collect();
                match out.last_mut() {
                    Some(last) if in_array => {
                        if !last.is_empty() {
                            last.push(',');
                        }
                        last.push_str(&word);
                    }
                    _ => out.push(word),
                }
            }
            _ => {}
        }
    }
    out
}

/// Every check a route's own code makes, as `section/value[/permissions]`.
fn checks(body: &str) -> Vec<String> {
    let mut found = Vec::new();
    for call in ["request_authorization_check(", "addAclRestrictions("] {
        for after in body.split(call).skip(1) {
            let args = &after[..after.find(')').expect("closing parenthesis")];
            let check = arguments(args).join("/");
            if !found.contains(&check) {
                found.push(check);
            }
        }
    }
    found
}

struct Route {
    method: String,
    path: String,
    checks: Vec<String>,
    /// Its checks are in a controller the route file names.
    in_controller: bool,
    unimplemented: bool,
}

fn openemr_routes() -> Vec<Route> {
    let lines: Vec<&str> = ROUTES.lines().collect();
    let starts: Vec<usize> = (0..lines.len())
        .filter(|i| route_key(lines[*i]).is_some())
        .collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, at)| {
            let end = starts.get(n + 1).copied().unwrap_or(lines.len());
            let body = lines[*at..end].join("\n");
            let (method, path) = route_key(lines[*at]).expect("route");
            Route {
                method: method.to_owned(),
                path: path.to_owned(),
                checks: checks(&body),
                in_controller: body.contains("FhirTaskRestController("),
                unimplemented: lines[*at].contains("fhirWriteNotImplemented("),
            }
        })
        .collect()
}

#[test]
fn the_fhir_route_table_lists_openemrs_routes() {
    let rows: Vec<Vec<&str>> = SPEC
        .lines()
        .map(|line| line.split('|').map(str::trim).collect::<Vec<_>>())
        .filter(|cells| cells.get(1).is_some_and(|c| c.parse::<u32>().is_ok()))
        .collect();
    let openemr = openemr_routes();
    assert_eq!(openemr.len(), 136, "OpenEMR 8.6.0 has 136 FHIR routes");
    assert_eq!(rows.len(), openemr.len());
    for (i, (row, route)) in rows.iter().zip(&openemr).enumerate() {
        let n = i + 1;
        let code = |c: &str| c.trim_matches('`').to_owned();
        assert_eq!(
            (code(row[2]), code(row[3])),
            (route.method.clone(), route.path.clone()),
            "row {n}"
        );
        let access = row[4];
        assert_eq!(
            access.ends_with("(controller)"),
            route.in_controller,
            "row {n}"
        );
        assert_eq!(
            access.starts_with("answers `405`"),
            route.unimplemented,
            "row {n}"
        );
        if route.in_controller || route.unimplemented {
            continue;
        }
        let stated: Vec<String> = access
            .split(" and ")
            .filter(|a| a.starts_with('`'))
            .map(code)
            .collect();
        assert_eq!(stated, route.checks, "row {n}");
    }
}
