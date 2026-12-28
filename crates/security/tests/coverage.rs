//! Every threat of the model has a test, or the milestone that will cover it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap()
}

/// The rows of the tables that start with the name of a threat, such as `S1`.
fn threats(document: &str) -> BTreeMap<&str, Vec<&str>> {
    let mut found = BTreeMap::new();
    for line in document.lines() {
        let cells: Vec<_> = line.split('|').skip(1).map(str::trim).collect();
        let Some((id, rest)) = cells.split_first() else {
            continue;
        };
        let mut letters = id.chars();
        let is_threat = letters.next().is_some_and(|kind| "STRIDE".contains(kind))
            && letters.as_str().parse::<u32>().is_ok();
        if is_threat {
            assert!(found.insert(*id, rest.to_vec()).is_none(), "{id} is twice");
        }
    }
    found
}

/// The text of every file that can have tests.
fn sources(folder: &Path, text: &mut String) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, text);
        } else if path
            .extension()
            .is_some_and(|end| end == "rs" || end == "ts")
        {
            text.push_str(&fs::read_to_string(path).unwrap());
        }
    }
}

#[test]
fn every_threat_is_covered() {
    let model = read("docs/architecture/threat-model.md");
    let coverage = read("docs/security/coverage.md");
    let (model, coverage) = (threats(&model), threats(&coverage));
    assert!(model.len() >= 28, "the threat model cannot be read");
    let (model, listed): (Vec<_>, Vec<_>) = (model.keys().collect(), coverage.keys().collect());
    assert_eq!(model, listed);

    let mut code = String::new();
    for folder in ["app/src", "app/tests", "crates", "ui/src"] {
        sources(&root().join(folder), &mut code);
    }
    let ignored: Vec<_> = code
        .split("#[ignore")
        .skip(1)
        .filter_map(|after| after.split_once("fn ")?.1.split('(').next())
        .collect();
    for (id, cells) in coverage {
        let [tests, later, ..] = cells[..] else {
            panic!("{id} needs its tests and its milestone");
        };
        let tests: Vec<_> = tests.split('`').skip(1).step_by(2).collect();
        assert!(!tests.is_empty() || !later.is_empty(), "{id} has nothing");
        for test in tests {
            assert!(!ignored.contains(&test), "{id}: `{test}` does not run");
            let exists = code.contains(&format!("fn {test}()"))
                || code.contains(&format!("it('{test}'"))
                || (test.starts_with("scripts/") && root().join(test).is_file());
            assert!(exists, "{id}: there is no test `{test}`");
        }
    }
}
