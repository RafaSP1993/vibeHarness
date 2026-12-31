use std::time::Duration;

use domain::Host;
use rusqlite::Connection;
use security::{MemoryKeys, Secret};
use serde_json::json;
use store::Retention;
use tauri::Manager;
use tempfile::{TempDir, tempdir};

use super::*;
use crate::chat::Chat;
use crate::status::Database;
use crate::testing::{app, app_in, call, main, new_chat, send};
use crate::windows::{MAIN, PROTECTED, Section, open_protected};

const DAY: Millis = 24 * 60 * 60 * 1000;
const NOW: Millis = 1_798_489_800_000;

struct Data {
    dir: TempDir,
    store: Store,
    keys: Arc<MemoryKeys>,
}

impl Data {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let store = Store::open(&dir.path().join(DATABASE)).unwrap();
        let keys = Arc::default();
        Self { dir, store, keys }
    }

    fn backups(&self) -> Backups {
        Backups::new(self.dir.path(), self.keys.clone())
    }

    fn write(&self, value: &'static str) {
        let write = move |connection: &Connection| {
            let sql = "INSERT INTO app_info VALUES ('k', ?1)
                       ON CONFLICT (key) DO UPDATE SET value = ?1";
            connection.execute(sql, [value])?;
            Ok(())
        };
        block_on(self.store.write(write)).unwrap();
    }

    /// Closes the app and opens it again.
    fn start_again(self) -> Self {
        block_on(self.store.close());
        finish(self.dir.path()).unwrap();
        let store = Store::open(&self.dir.path().join(DATABASE)).unwrap();
        confirm(self.dir.path()).unwrap();
        Self { store, ..self }
    }

    fn dump(&self) -> Vec<String> {
        block_on(self.store.read(|connection| Ok(dump(connection)))).unwrap()
    }
}

/// Every row of every table, as text.
fn dump(connection: &Connection) -> Vec<String> {
    let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name";
    let mut tables = connection.prepare(sql).unwrap();
    let tables = tables.query_map([], |row| row.get::<_, String>(0)).unwrap();
    let mut all = Vec::new();
    for table in tables.map(Result::unwrap) {
        let mut rows = connection
            .prepare(&format!("SELECT * FROM {table}"))
            .unwrap();
        let columns = rows.column_count();
        let mut rows = rows.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let values: Vec<rusqlite::types::Value> =
                (0..columns).map(|i| row.get(i).unwrap()).collect();
            all.push(format!("{table}: {values:?}"));
        }
    }
    all
}

fn names(folder: &Path) -> Vec<String> {
    let files = fs::read_dir(folder).unwrap();
    let name = |file: io::Result<fs::DirEntry>| file.unwrap().file_name().into_string().unwrap();
    let mut names: Vec<_> = files.map(name).collect();
    names.sort();
    names
}

#[test]
fn makes_one_copy_a_day() {
    let data = Data::new();
    let backups = data.backups();
    for hour in 0..72 {
        assert!(backups.daily(&data.store, NOW + hour * DAY / 24));
    }
    // From 20:30 of the first day: four different days.
    let copies = backups.list();
    assert_eq!(copies.len(), 4);
    assert!(copies.is_sorted_by(|a, b| a.at > b.at));
    assert_eq!(names(&backups.folder()).len(), 4);
    assert_eq!(backups.problem(), None);
}

#[test]
fn makes_the_missing_copy_when_the_folder_returns() {
    let data = Data::new();
    let backups = data.backups();
    let disk = tempdir().unwrap();
    let folder = disk.path().join("copies");
    fs::create_dir(&folder).unwrap();
    backups.set_folder(folder.clone()).unwrap();
    fs::remove_dir(&folder).unwrap();
    assert!(!backups.daily(&data.store, NOW));
    assert_eq!(backups.problem(), Some("backup_folder_missing"));
    assert!(!folder.exists(), "it does not create the folder of a disk");

    fs::create_dir(&folder).unwrap();
    // Also after opening the app again.
    let backups = data.backups();
    assert_eq!(backups.folder(), folder);
    assert!(backups.daily(&data.store, NOW + 1));
    assert_eq!(backups.problem(), None);
    assert_eq!(names(&folder).len(), 1);
}

#[test]
fn a_folder_that_cannot_be_used_is_refused() {
    let data = Data::new();
    let backups = data.backups();
    let before = backups.folder();
    let answer = backups.set_folder(data.dir.path().join("nothing"));
    assert_eq!(answer.unwrap_err().code(), "backup_folder_not_writable");
    assert_eq!(backups.folder(), before);
}

#[test]
fn never_touches_the_files_of_others() {
    let data = Data::new();
    let backups = data.backups();
    let disk = tempdir().unwrap();
    backups.set_folder(disk.path().into()).unwrap();
    let old = backups
        .make(Kind::Daily, &data.store, NOW - 100 * DAY)
        .unwrap()
        .name;
    let others = ["notes.txt", "vibeharness.vhb", &format!("{old}.bak")];
    for name in others {
        fs::write(disk.path().join(name), "x").unwrap();
    }
    assert!(backups.daily(&data.store, NOW));
    let left = names(disk.path());
    assert!(
        others
            .iter()
            .all(|name| left.iter().any(|left| left == name))
    );
    assert!(!left.contains(&old));
    assert_eq!(left.len(), others.len() + 1);
}

#[test]
fn never_deletes_the_copies_of_another_computer() {
    let disk = tempdir().unwrap();
    let first = Data::new();
    let backups = first.backups();
    backups.set_folder(disk.path().into()).unwrap();
    for day in [50, 49, 1] {
        assert!(backups.daily(&first.store, NOW - day * DAY));
    }
    let copies = names(disk.path());
    let recovery = backups.recovery().unwrap();

    let second = Data::new();
    let backups = second.backups();
    backups.set_folder(disk.path().into()).unwrap();
    // Its own copy is missing, even if the other computer made one that day.
    assert!(backups.daily(&second.store, NOW - DAY + 1000));
    assert!(backups.daily(&second.store, NOW));
    let newest = &backups
        .list()
        .into_iter()
        .find(|copy| copies.contains(&copy.name));
    let name = &newest.as_ref().unwrap().name;
    backups
        .restore(name, Some(&recovery), &second.store, NOW)
        .unwrap();
    let left = names(disk.path());
    assert!(copies.iter().all(|name| left.contains(name)), "{left:?}");
    assert_eq!(left.len(), copies.len() + 2);
}

#[test]
fn a_restore_deletes_no_copy() {
    let data = Data::new();
    let backups = data.backups();
    let copy = backups.make(Kind::Manual, &data.store, NOW).unwrap();
    let later = NOW + 100 * DAY;
    backups
        .restore(&copy.name, None, &data.store, later)
        .unwrap();
    assert!(backups.list().contains(&copy));
}

#[test]
fn the_copies_of_an_earlier_folder_also_grow_old() {
    let data = Data::new();
    let backups = data.backups();
    let (before, after) = (tempdir().unwrap(), tempdir().unwrap());
    backups.set_folder(before.path().into()).unwrap();
    let old = backups
        .make(Kind::Manual, &data.store, NOW - 27 * DAY)
        .unwrap();
    backups.set_folder(after.path().into()).unwrap();
    let backups = data.backups();
    assert!(backups.list().contains(&old));
    assert!(backups.daily(&data.store, NOW));
    assert_eq!(names(before.path()), [old.name]);
    assert!(backups.daily(&data.store, NOW + 2 * DAY));
    assert!(names(before.path()).is_empty());
}

#[test]
fn a_cut_leaves_nothing_behind() {
    let data = Data::new();
    let restored = data.dir.path().join("restore.part");
    let wal = data.dir.path().join("restore.part-wal");
    fs::write(&restored, "the whole database").unwrap();
    fs::write(&wal, "x").unwrap();
    let backups = data.backups();
    assert!(!restored.exists() && !wal.exists());

    fs::create_dir_all(backups.folder()).unwrap();
    let part = |at| format!("{}.part", names::name(Kind::Daily, at));
    let (old, recent) = (part(NOW - 2 * DAY), part(NOW - DAY / 24));
    for name in [&old, &recent, "other.vhb.part"] {
        fs::write(backups.folder().join(name), "x").unwrap();
    }
    assert!(backups.daily(&data.store, NOW));
    let left = names(&backups.folder());
    assert!(!left.contains(&old));
    // It can be of another computer, which is making it now.
    assert!(left.contains(&recent) && left.contains(&"other.vhb.part".into()));
}

#[test]
fn what_a_restore_brings_back_is_not_deleted_at_once() {
    let data = Data::new();
    block_on(data.store.save_retention(Retention::Days(30))).unwrap();
    let backups = data.backups();
    let copy = backups.make(Kind::Manual, &data.store, NOW).unwrap();
    backups.restore(&copy.name, None, &data.store, NOW).unwrap();
    let data = data.start_again();
    let retention = block_on(data.store.retention()).unwrap();
    assert_eq!(retention, Retention::Forever);
}

#[test]
fn a_restore_keeps_the_spending_of_today() {
    let data = Data::new();
    let now = store::now();
    let backups = data.backups();
    let copy = backups.make(Kind::Manual, &data.store, now).unwrap();
    let cost = domain::Micros::new(7).unwrap();
    let spent = block_on(data.store.reserve(domain::Id::new(), cost, now)).unwrap();
    block_on(data.store.settle(spent, cost)).unwrap();
    backups.restore(&copy.name, None, &data.store, now).unwrap();
    let data = data.start_again();
    let day = block_on(data.store.day_spending(now)).unwrap();
    assert_eq!(day.used, cost);
}

#[test]
fn a_restored_copy_allows_nothing_more() {
    let data = Data::new();
    let store = &data.store;
    let allow = |project, names: &[&str]| {
        let mut list = block_on(store.project_providers(project)).unwrap();
        list.allowed = names.iter().map(ToString::to_string).collect();
        block_on(store.save_project_providers(list)).unwrap();
    };
    let [kept, smaller, deleted] = ["Kept", "Smaller", "Deleted"].map(|name| {
        let project = block_on(store.create_project(domain::Id::new(), name));
        let id = project.unwrap().id;
        allow(id, &["anthropic", "mistral", "openai"]);
        id
    });
    block_on(store.save_default_providers(vec!["openai".into()])).unwrap();
    let backups = data.backups();
    let copy = backups.make(Kind::Manual, store, NOW).unwrap();

    allow(kept, &["anthropic", "gemini", "mistral", "openai"]);
    allow(smaller, &[]);
    let _ = block_on(store.mark_project(deleted)).unwrap();
    while block_on(store.delete_next_marked()).unwrap() {}
    block_on(store.save_default_providers(vec!["mistral".into()])).unwrap();
    backups.restore(&copy.name, None, store, NOW).unwrap();

    let data = data.start_again();
    let allowed = |project| {
        let list = block_on(data.store.project_providers(project));
        list.unwrap().allowed
    };
    assert_eq!(allowed(kept), ["anthropic", "mistral", "openai"]);
    assert!(allowed(smaller).is_empty());
    assert_eq!(allowed(deleted), ["mistral"]);
    let default = block_on(data.store.default_providers()).unwrap();
    assert_eq!(default, ["mistral"]);
}

#[test]
fn a_failed_copy_deletes_no_old_one() {
    let data = Data::new();
    let backups = data.backups();
    let first = backups
        .make(Kind::Daily, &data.store, NOW - 100 * DAY)
        .unwrap();
    block_on(data.store.close());
    assert!(!backups.daily(&data.store, NOW));
    assert_eq!(backups.problem(), Some("backup_failed"));
    assert_eq!(backups.list(), [first]);
}

#[test]
fn a_copy_leaves_nothing_readable() {
    let data = Data::new();
    data.write("INVENTED-SECRET-TEXT");
    let backups = data.backups();
    backups.make(Kind::Manual, &data.store, NOW).unwrap();
    let copy = fs::read(backups.folder().join(&backups.list()[0].name)).unwrap();
    let has = |text: &str| copy.windows(text.len()).any(|part| part == text.as_bytes());
    assert!(!has("INVENTED") && !has("SQLite"));
    let left = names(data.dir.path());
    assert!(!left.iter().any(|name| name.ends_with(".part")), "{left:?}");
}

#[test]
fn a_restored_copy_matches_the_original() {
    let data = Data::new();
    data.write("the original");
    let original = data.dump();
    let backups = data.backups();
    let copy = backups.make(Kind::Manual, &data.store, NOW).unwrap();
    data.write("something later");
    backups
        .restore(&copy.name, None, &data.store, NOW + 5000)
        .unwrap();
    assert_ne!(
        data.dump(),
        original,
        "nothing changes until the next start"
    );

    let data = data.start_again();
    let restored = data.dump();
    let (audit, rest): (Vec<_>, Vec<_>) = (restored.iter())
        .filter(|row| !original.contains(row))
        .partition(|row| row.starts_with("audit_log"));
    assert_eq!((audit.len(), rest.len()), (1, 0), "only the record of it");
    assert!(original.iter().all(|row| restored.contains(row)));
    let intact = block_on(data.store.read(audit::verify)).unwrap();
    assert!(matches!(intact, audit::Integrity::Intact { .. }));

    // The data that was replaced is also in a copy.
    let backups = data.backups();
    let kinds: Vec<_> = backups.list().iter().map(|copy| copy.kind).collect();
    assert_eq!(kinds, [Kind::BeforeRestore, Kind::Manual]);
    let before = backups.list()[0].name.clone();
    backups
        .restore(&before, None, &data.store, NOW + 9000)
        .unwrap();
    let data = data.start_again();
    assert!(
        data.dump()
            .iter()
            .any(|row| row.contains("something later"))
    );
}

#[test]
fn restores_with_the_recovery_key_on_another_computer() {
    let first = Data::new();
    first.write("from the first computer");
    let backups = first.backups();
    let disk = tempdir().unwrap();
    backups.set_folder(disk.path().into()).unwrap();
    let copy = backups.make(Kind::Manual, &first.store, NOW).unwrap();
    let recovery = backups.recovery().unwrap();

    let second = Data::new();
    let backups = second.backups();
    backups.set_folder(disk.path().into()).unwrap();
    let restore = |recovery| backups.restore(&copy.name, recovery, &second.store, NOW);
    let code = |answer: Result<(), Problem>| answer.unwrap_err().code();
    assert_eq!(code(restore(None)), "backup_needs_recovery");
    backups
        .make(Kind::Manual, &second.store, NOW + 1000)
        .unwrap();
    assert_eq!(
        code(restore(None)),
        "backup_needs_recovery",
        "now with its own key"
    );
    assert_eq!(code(restore(Some("ABCDE"))), "backup_bad_recovery");
    restore(Some(&recovery)).unwrap();
    let second = second.start_again();
    assert!(
        second
            .dump()
            .iter()
            .any(|row| row.contains("from the first"))
    );
}

#[test]
fn what_is_not_a_good_copy_changes_nothing() {
    let data = Data::new();
    data.write("mine");
    let backups = data.backups();
    let copy = backups.make(Kind::Manual, &data.store, NOW).unwrap();
    let path = backups.folder().join(&copy.name);
    let mut bytes = fs::read(&path).unwrap();
    bytes[5000] ^= 1;
    fs::write(&path, bytes).unwrap();
    for (name, code) in [
        (copy.name.as_str(), "backup_damaged"),
        ("../vibeharness.db", "backup_not_found"),
        ("", "backup_not_found"),
    ] {
        let answer = backups.restore(name, None, &data.store, NOW);
        assert_eq!(answer.unwrap_err().code(), code);
    }
    let left = names(data.dir.path());
    assert!(
        !left.iter().any(|name| name.starts_with("restore")),
        "{left:?}"
    );
    let data = data.start_again();
    assert!(data.dump().iter().any(|row| row.contains("mine")));
}

#[test]
fn an_unreadable_key_is_never_replaced() {
    let data = Data::new();
    let host = Host::parse("other.example.com").unwrap();
    let other = Secret::parse("INVENTED".into()).unwrap();
    data.keys.set("backup", &host, other).unwrap();
    let answer = data.backups().make(Kind::Manual, &data.store, NOW);
    assert_eq!(answer.unwrap_err().code(), "key_store_unavailable");
    assert_eq!(data.keys.host("backup"), Ok(Some(host)));
}

#[test]
fn a_new_key_has_to_be_saved_by_the_user_again() {
    let data = Data::new();
    let backups = data.backups();
    let first = backups.recovery().unwrap();
    assert_eq!(first, backups.recovery().unwrap());
    backups.set_recovery_saved().unwrap();
    assert!(data.backups().recovery_saved());
    data.keys.delete("backup").unwrap();
    backups.make(Kind::Manual, &data.store, NOW).unwrap();
    assert!(!data.backups().recovery_saved());
    assert_ne!(first, backups.recovery().unwrap());
}

/// A database of milestone 1, before there were conversations.
fn old_database(folder: &Path) {
    let connection = Connection::open(folder.join(DATABASE)).unwrap();
    for migration in [
        include_str!("../../../crates/store/src/migrations/001_init.sql"),
        include_str!("../../../crates/store/src/migrations/002_security.sql"),
    ] {
        connection.execute_batch(migration).unwrap();
    }
    connection.pragma_update(None, "user_version", 2).unwrap();
}

fn version(folder: &Path) -> u32 {
    let connection = Connection::open(folder.join(DATABASE)).unwrap();
    let read = |row: &rusqlite::Row| row.get(0);
    connection
        .query_row("PRAGMA user_version", [], read)
        .unwrap()
}

#[test]
fn a_migration_waits_for_its_copy() {
    let dir = tempdir().unwrap();
    old_database(dir.path());
    // A file where the folder should be.
    let folder = dir.path().join("backups");
    fs::write(&folder, "x").unwrap();
    let app = app_in(dir.path());
    let status = app.state::<Database>().status();
    assert_eq!(status.unwrap_err().code, "backup_before_update_failed");
    assert_eq!(version(dir.path()), 2);
    drop(app);

    fs::remove_file(&folder).unwrap();
    let app = app_in(dir.path());
    app.state::<Database>().status().unwrap();
    let copies = app.state::<Arc<Backups>>().list();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].kind, Kind::BeforeUpdate);
    assert!(version(dir.path()) > 2);
    block_on(app.state::<Database>().close());
}

#[test]
fn a_restored_database_that_does_not_open_is_undone() {
    let data = Data::new();
    data.write("mine");
    block_on(data.store.close());
    let bad = data.dir.path().join("staged");
    fs::write(&bad, "this is not a database, but it has the name of one").unwrap();
    swap::prepare(data.dir.path(), &bad).unwrap();
    let app = app_in(data.dir.path());
    let database = app.state::<Database>();
    database.status().unwrap();
    let rows = block_on(
        database
            .store()
            .unwrap()
            .read(|connection| Ok(dump(connection))),
    );
    assert!(rows.unwrap().iter().any(|row| row.contains("mine")));
    let window = app.get_webview_window(MAIN).unwrap();
    let notice = call(&window, "backups_notice", json!({})).unwrap();
    assert_eq!(notice, "restore_undone");
    block_on(database.close());
}

#[test]
fn the_commands_copy_and_restore() {
    let (app, dir) = app();
    open_protected(app.handle(), Section::Keys).unwrap();
    let window = app.get_webview_window(PROTECTED).unwrap();
    let state = || call(&window, "backups_get", json!({})).unwrap();
    let first = state();
    assert_eq!(first["copies"], json!([]));
    assert_eq!(first["problem"], json!(null));
    assert_eq!(first["recovery_saved"], json!(false));
    assert_eq!(first["folder"], json!(dir.path().join("backups")));

    call(&window, "backups_create", json!({})).unwrap();
    call(&window, "backups_folder_pick", json!({})).unwrap();
    let copies = state()["copies"].clone();
    assert_eq!(copies.as_array().unwrap().len(), 1);
    assert_eq!(copies[0]["kind"], "manual");

    let key = call(&window, "backup_key_show", json!({})).unwrap();
    assert_eq!(key.as_str().unwrap().len(), 65);
    call(&window, "backup_key_saved", json!({})).unwrap();
    assert_eq!(state()["recovery_saved"], json!(true));

    let restore =
        |name: &serde_json::Value| call(&window, "backups_restore", json!({ "name": name }));
    assert_eq!(
        restore(&json!("x")).unwrap_err()["code"],
        "backup_not_found"
    );
    // Another question follows without a pause, because the answer was "yes".
    std::thread::sleep(Duration::from_millis(10));
    let main = main(&app);
    let chat = new_chat(&main);
    send(&main, &chat, &"una respuesta larga ".repeat(50)).unwrap();
    let refused = restore(&copies[0]["name"]).unwrap_err();
    assert_eq!(refused["code"], "turn_running");
    let running = call(&main, "messages_list", json!({ "instanceId": chat })).unwrap();
    let turn = json!({ "turnId": running["items"][0]["turn_id"] });
    call(&main, "turns_stop", turn).unwrap();
    while app.state::<Chat>().started().unwrap().is_busy() {
        std::thread::sleep(Duration::from_millis(10));
    }
    restore(&copies[0]["name"]).unwrap();
    assert!(dir.path().join("restore.db").exists());
    block_on(app.state::<Database>().close());
}

#[test]
fn says_when_the_copies_need_the_user() {
    use super::commands::{BackupsNotice, notice};

    let data = Data::new();
    let backups = data.backups();
    // The first copy is being made.
    assert_eq!(notice(&backups, NOW), Some(BackupsNotice::KeyNotSaved));
    backups.make(Kind::Daily, &data.store, NOW).unwrap();
    backups.set_recovery_saved().unwrap();
    assert_eq!(notice(&backups, NOW + 3 * DAY), None);
    assert_eq!(
        notice(&backups, NOW + 3 * DAY + 1),
        Some(BackupsNotice::Old)
    );
    fs::remove_dir_all(backups.folder()).unwrap();
    fs::write(backups.folder(), "not a folder").unwrap();
    assert_eq!(notice(&backups, NOW), None);
    assert!(!backups.daily(&data.store, NOW));
    assert_eq!(notice(&backups, NOW), Some(BackupsNotice::Old));
}
