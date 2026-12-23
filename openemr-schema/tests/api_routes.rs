//! The standard API's route table (`api:AP6.9`) against OpenEMR's own route
//! file (`upstream/_rest_routes_standard.inc.php`): the same routes, in the
//! same order, with the same ACL checks.

const ROUTES: &str = include_str!("../upstream/_rest_routes_standard.inc.php");
const SPEC: &str = include_str!("../../spec/api/index.md");

const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// A route key at the start of a line: `"GET /api/x" =>` or with single
/// quotes, the arrow on the same line or the next.
fn route_key(line: &str, next: Option<&str>) -> Option<String> {
    let t = line.trim_start();
    let quote = t.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let rest = &t[1..];
    let end = rest.find(quote)?;
    let key = &rest[..end];
    let (method, path) = key.split_once(' ')?;
    if !METHODS.contains(&method) || !path.starts_with("/api/") {
        return None;
    }
    let after = rest[end + 1..].trim_start();
    let arrow = after.starts_with("=>")
        || (after.is_empty() && next.is_some_and(|n| n.trim_start().starts_with("=>")));
    arrow.then(|| key.to_owned())
}

/// The quoted arguments after `$request,` in each
/// `request_authorization_check(...)`, joined with `/`; an array of return
/// values is joined with `,`.
fn acl_checks(body: &str) -> Vec<String> {
    let mut found = Vec::new();
    for call in body.split("request_authorization_check(").skip(1) {
        let args = &call[..call.find(')').expect("closing parenthesis")];
        // An array of return values, any one of which suffices: "a,b".
        let args = args
            .replace(['[', ']'], "")
            .replace("', '", ";")
            .replace("','", ";");
        let parts: Vec<&str> = args
            .split(',')
            .skip(1)
            .map(|a| a.trim().trim_matches(['"', '\'']))
            .filter(|a| !a.is_empty())
            .collect();
        let check = parts.join("/").replace(';', ",");
        if !found.contains(&check) {
            found.push(check);
        }
    }
    found
}

/// (method, path, ACL checks) for each route in OpenEMR's file.
fn openemr_routes() -> Vec<(String, String, Vec<String>)> {
    let lines: Vec<&str> = ROUTES.lines().collect();
    let starts: Vec<(usize, String)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| route_key(l, lines.get(i + 1).copied()).map(|k| (i, k)))
        .collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, (at, key))| {
            let end = starts.get(n + 1).map_or(lines.len(), |(next, _)| *next);
            let body = lines[*at..end].join("\n");
            let (method, path) = key.split_once(' ').expect("method and path");
            (method.to_owned(), path.to_owned(), acl_checks(&body))
        })
        .collect()
}

/// (method, path, ACL checks) for each row of the spec's table.
fn spec_routes() -> Vec<(String, String, Vec<String>)> {
    SPEC.lines()
        .filter(|l| {
            l.starts_with("| ")
                && l.split('|')
                    .nth(1)
                    .is_some_and(|c| c.trim().parse::<u32>().is_ok())
        })
        .map(|row| {
            let cells: Vec<&str> = row.split('|').map(str::trim).collect();
            let code = |c: &str| c.trim_matches('`').to_owned();
            let acl = cells[4]
                .split(" and ")
                .filter(|a| a.starts_with('`'))
                .map(code)
                .collect();
            (code(cells[2]), code(cells[3]), acl)
        })
        .collect()
}

#[test]
fn the_route_table_lists_openemrs_routes() {
    let openemr = openemr_routes();
    assert_eq!(openemr.len(), 100, "OpenEMR 8.6.0 has 100 standard routes");
    let spec = spec_routes();
    for (i, (ours, theirs)) in spec.iter().zip(&openemr).enumerate() {
        assert_eq!(ours, theirs, "row {}", i + 1);
    }
    // The rows after OpenEMR's are the routes this rewrite adds (`AP6.131`).
    assert_eq!(spec.len(), openemr.len() + 1);
}
