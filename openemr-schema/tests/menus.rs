//! Every screen OpenEMR's menus reach is in the user interface's inventory
//! (`UI8.1`), read from the menu files in `upstream/menus/`.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A menu's address as the inventory writes it: its path without the leading
/// slash, and for `controller.php`, which serves many screens, the first word
/// of its query as well.
fn screen(address: &str) -> String {
    let address = address.trim_start_matches('/');
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    if path == "controller.php" {
        let first = query.split(['&', '=']).next().unwrap_or("");
        format!("{path}?{first}")
    } else {
        path.to_owned()
    }
}

/// The screens of one menu file: the value of each `"url"`.
fn screens(menu: &str) -> Vec<String> {
    menu.split("\"url\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').nth(1))
        .map(|address| screen(&address.replace("\\/", "/")))
        .filter(|address| !address.is_empty())
        .collect()
}

/// The paths the inventory names, between backticks: the text after the rules.
fn inventory() -> BTreeSet<String> {
    let text = fs::read_to_string(root().join("../spec/ui/index.md")).expect("the specification");
    let (_, tables) = text.split_once("\n### ").expect("the inventory");
    tables
        .lines()
        .filter(|line| line.starts_with('|'))
        .flat_map(|line| line.split('`').skip(1).step_by(2))
        .map(str::to_owned)
        .collect()
}

/// Whether an inventory's path names a screen: the whole path or its end, a
/// directory above it, or with `*` for part of a file's name.
fn names(entry: &str, screen: &str) -> bool {
    let (entry, screen) = (format!("/{entry}"), format!("/{screen}"));
    if entry.ends_with('/') {
        return entry.len() > 1 && screen.contains(&entry);
    }
    match entry.split_once('*') {
        None => screen.ends_with(&entry),
        Some((before, after)) => screen.strip_suffix(after).is_some_and(|start| {
            start
                .rfind(before)
                .is_some_and(|at| !start[at + before.len()..].contains('/'))
        }),
    }
}

#[test]
fn every_menu_screen_is_in_the_inventory() {
    let inventory = inventory();
    let mut read = 0;
    let mut missing = BTreeSet::new();
    for menu in fs::read_dir(root().join("upstream/menus")).expect("the menu files") {
        let text = fs::read_to_string(menu.expect("a menu file").path()).expect("a menu's text");
        for screen in screens(&text) {
            read += 1;
            if !inventory.iter().any(|entry| names(entry, &screen)) {
                missing.insert(screen);
            }
        }
    }
    // OpenEMR 8.6.0's five menu files hold this many addresses.
    assert_eq!(read, 198, "the menu files were not read whole");
    assert!(missing.is_empty(), "not in spec/ui/index.md: {missing:#?}");
}

#[test]
fn a_path_names_only_its_own_screen() {
    assert!(names(
        "reports/*.php",
        "interface/reports/encounters_report.php"
    ));
    assert!(names(
        "modules/",
        "interface/modules/zend_modules/public/Installer"
    ));
    assert!(names(
        "history/history.php",
        "interface/patient_file/history/history.php"
    ));
    assert!(!names(
        "story.php",
        "interface/patient_file/history/history.php"
    ));
    assert!(!names("reports/*.php", "interface/reports/more/other.php"));
    assert!(!names(
        "controller.php?document",
        &screen("/controller.php?practice_settings&action=list")
    ));
}
