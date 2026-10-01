use ebi_kaikei_lib::database::SharedConnection;
use rusqlite::Connection;
use std::{
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};

fn connection() -> SharedConnection {
    let connection = Connection::open_in_memory().expect("open in-memory database");
    connection
        .execute_batch(
            "CREATE TABLE state (value TEXT NOT NULL); INSERT INTO state VALUES ('before');",
        )
        .expect("initialize test state");
    SharedConnection::new(connection)
}

#[test]
fn queued_old_command_cannot_write_restored_database_but_fresh_snapshot_can() {
    let shared = connection();
    let old_snapshot = shared.clone();
    let worker_snapshot = old_snapshot.clone();
    let held_connection = shared.lock().expect("lock database before queued command");
    let (started_tx, started_rx) = mpsc::channel();
    let (finished_tx, finished_rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        started_tx.send(()).expect("notify worker start");
        let result = worker_snapshot
            .lock()
            .map_err(|error| error.to_string())
            .and_then(|connection| {
                connection
                    .execute("UPDATE state SET value = 'stale command'", [])
                    .map_err(|error| error.to_string())
            });
        finished_tx.send(result).expect("send worker result");
    });

    started_rx
        .recv_timeout(Duration::from_secs(1))
        .expect("worker started");
    assert!(finished_rx.recv_timeout(Duration::from_millis(50)).is_err());

    let restore = shared
        .clone()
        .begin_restore()
        .expect("reserve restore while an old command is queued");
    let during_restore = shared.clone();
    assert!(during_restore.lock().is_err());
    drop(held_connection);

    {
        let connection = restore
            .lock_connection()
            .expect("restore can access the protected connection");
        connection
            .execute("UPDATE state SET value = 'restored database'", [])
            .expect("write restored state");
    }
    drop(restore);

    assert!(finished_rx
        .recv_timeout(Duration::from_secs(1))
        .expect("old command leaves the queue")
        .is_err());
    worker.join().expect("join old command");
    assert!(old_snapshot.lock().is_err());

    let fresh_snapshot = shared.clone();
    let connection = fresh_snapshot.lock().expect("fresh snapshot is usable");
    let value: String = connection
        .query_row("SELECT value FROM state", [], |row| row.get(0))
        .expect("read restored state");
    assert_eq!(value, "restored database");
}

#[test]
fn concurrent_restore_is_rejected_and_commands_are_gated_while_it_runs() {
    let shared = connection();
    let restore = shared
        .clone()
        .begin_restore()
        .expect("reserve first restore");
    let during_restore = shared.clone();

    assert!(during_restore.lock().is_err());
    assert!(shared.clone().begin_restore().is_err());

    drop(restore);
    assert!(shared.clone().lock().is_ok());
}

#[test]
fn dropping_an_aborted_restore_releases_gate_and_invalidates_old_snapshots() {
    let shared = connection();
    let before_restore = shared.clone();
    let restore = shared.clone().begin_restore().expect("reserve restore");
    let during_restore = shared.clone();
    assert!(during_restore.lock().is_err());

    drop(restore);

    assert!(before_restore.lock().is_err());
    assert!(during_restore.lock().is_err());
    assert!(shared.clone().lock().is_ok());
}

#[test]
fn restore_waits_for_an_active_csv_picker_then_clears_its_published_preview() {
    let shared = connection();
    let selection = Arc::new(Mutex::new(None::<String>));
    let picker_connection = shared.clone();
    let picker_selection = Arc::clone(&selection);
    let (locked_tx, locked_rx) = mpsc::channel();
    let (publish_tx, publish_rx) = mpsc::channel();
    let (published_tx, published_rx) = mpsc::channel();
    let picker = thread::spawn(move || {
        let connection = picker_connection
            .lock()
            .expect("picker acquires the database before opening the dialog");
        locked_tx.send(()).expect("signal picker lock");
        publish_rx.recv().expect("wait for preview publication");
        *picker_selection.lock().expect("lock CSV selection") = Some("old-preview".to_owned());
        drop(connection);
        published_tx.send(()).expect("signal completed publication");
    });

    locked_rx
        .recv_timeout(Duration::from_secs(1))
        .expect("picker holds database connection");
    let restore = shared
        .clone()
        .begin_restore()
        .expect("reserve restore while picker is active");
    publish_tx.send(()).expect("allow old preview publication");
    published_rx
        .recv_timeout(Duration::from_secs(1))
        .expect("picker publishes before releasing its database lock");

    let _connection = restore
        .lock_connection()
        .expect("restore acquires connection after picker finishes");
    *selection.lock().expect("lock CSV selection") = None;
    drop(_connection);
    drop(restore);
    picker.join().expect("join picker worker");

    assert_eq!(*selection.lock().expect("read CSV selection"), None);
}
