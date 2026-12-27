#[test]
fn bundled_sqlite_is_recent() {
    let version = store::sqlite_version();
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().unwrap()).collect();
    assert!(
        parts.as_slice() >= [3, 51, 3].as_slice(),
        "SQLite {version} is too old"
    );
}

#[test]
fn must_fail() {
    assert_eq!(1, 2);
}
