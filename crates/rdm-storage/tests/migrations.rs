//! 迁移纪律：版本号与迁移步骤数一致、旧库无损升级、空库升级到最新、
//! 未来版本的库被拒绝。
//!
//! 这里的 v4 旧库是手写的 fixture（不调用 `apply_migrations`），
//! 因此当 `LATEST_SCHEMA_VERSION` 继续增长时，这些测试会真实地走完
//! v5 及之后的迁移步骤，而不是只在当前版本上空转。

use std::path::{Path, PathBuf};

use rdm_storage::migrations::{LATEST_SCHEMA_VERSION, MIGRATION_COUNT};
use rdm_storage::{DownloadDatabase, StoreError};
use rusqlite::types::Value;
use rusqlite::{params, Connection};

/// schema v4 的完整定义：初始表、校验和列、referrer 列与 task_files。
/// 列顺序与真实迁移历史一致（`ALTER TABLE` 追加的列排在末尾）。
const V4_SCHEMA: &str = r#"
    CREATE TABLE tasks (
        id TEXT PRIMARY KEY,
        url TEXT NOT NULL,
        destination TEXT NOT NULL,
        filename TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL,
        total_size INTEGER,
        downloaded INTEGER NOT NULL DEFAULT 0,
        connections INTEGER NOT NULL DEFAULT 8,
        supports_ranges INTEGER NOT NULL DEFAULT 0,
        etag TEXT,
        last_modified TEXT,
        error TEXT,
        created_at REAL NOT NULL,
        updated_at REAL NOT NULL,
        expected_sha256 TEXT,
        actual_sha256 TEXT,
        referrer TEXT
    );

    CREATE TABLE segments (
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        segment_index INTEGER NOT NULL,
        start_byte INTEGER NOT NULL,
        end_byte INTEGER,
        downloaded INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (task_id, segment_index)
    );

    CREATE TABLE task_files (
        task_id TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
        path TEXT NOT NULL,
        identity TEXT NOT NULL
    );
"#;

const TASK_COLUMNS: &str = "id, url, destination, filename, status, total_size, downloaded, \
     connections, supports_ranges, etag, last_modified, expected_sha256, actual_sha256, \
     referrer, error, created_at, updated_at";

fn user_version(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

fn rows(conn: &Connection, sql: &str) -> Vec<Vec<Value>> {
    let mut stmt = conn.prepare(sql).unwrap();
    let columns = stmt.column_count();
    stmt.query_map([], |row| {
        (0..columns)
            .map(|index| row.get::<_, Value>(index))
            .collect::<rusqlite::Result<Vec<_>>>()
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn text(value: &str) -> Value {
    Value::Text(value.to_string())
}

fn null() -> Value {
    Value::Null
}

/// 写出一个 `user_version = 4`、带若干行的旧库。
fn seed_v4_database(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(V4_SCHEMA).unwrap();
    conn.execute_batch("PRAGMA user_version = 4").unwrap();
    conn.execute(
        "INSERT INTO tasks (id, url, destination, filename, status, total_size, downloaded,
            connections, supports_ranges, etag, last_modified, error, created_at, updated_at,
            expected_sha256, actual_sha256, referrer)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            "task-1",
            "https://example.test/a.bin",
            "D:/dl",
            "a.bin",
            "completed",
            1000i64,
            1000i64,
            4i64,
            1i64,
            "etag-1",
            "Wed, 21 Oct 2015 07:28:00 GMT",
            Option::<String>::None,
            1_700_000_000.5f64,
            1_700_000_100.25f64,
            "a".repeat(64),
            "b".repeat(64),
            "https://example.test/page",
        ],
    )
    .unwrap();
    // 第二个任务把可空列全部留空，并带上错误信息。
    conn.execute(
        "INSERT INTO tasks (id, url, destination, filename, status, total_size, downloaded,
            connections, supports_ranges, etag, last_modified, error, created_at, updated_at,
            expected_sha256, actual_sha256, referrer)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            "task-2",
            "https://example.test/b.bin",
            "D:/dl",
            "b.bin",
            "paused",
            Option::<i64>::None,
            0i64,
            8i64,
            0i64,
            Option::<String>::None,
            Option::<String>::None,
            "boom",
            1_700_000_200.0f64,
            1_700_000_200.0f64,
            Option::<String>::None,
            Option::<String>::None,
            Option::<String>::None,
        ],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO segments (task_id, segment_index, start_byte, end_byte, downloaded) VALUES
            ('task-1', 0, 0, 499, 500),
            ('task-1', 1, 500, 999, 500),
            ('task-2', 0, 0, NULL, 0);
         INSERT INTO task_files (task_id, path, identity) VALUES
            ('task-1', 'D:/dl/a.bin', 'volume:index');",
    )
    .unwrap();
}

fn expected_task_rows() -> Vec<Vec<Value>> {
    vec![
        vec![
            text("task-1"),
            text("https://example.test/a.bin"),
            text("D:/dl"),
            text("a.bin"),
            text("completed"),
            Value::Integer(1000),
            Value::Integer(1000),
            Value::Integer(4),
            Value::Integer(1),
            text("etag-1"),
            text("Wed, 21 Oct 2015 07:28:00 GMT"),
            text(&"a".repeat(64)),
            text(&"b".repeat(64)),
            text("https://example.test/page"),
            null(),
            Value::Real(1_700_000_000.5),
            Value::Real(1_700_000_100.25),
        ],
        vec![
            text("task-2"),
            text("https://example.test/b.bin"),
            text("D:/dl"),
            text("b.bin"),
            text("paused"),
            null(),
            Value::Integer(0),
            Value::Integer(8),
            Value::Integer(0),
            null(),
            null(),
            null(),
            null(),
            null(),
            text("boom"),
            Value::Real(1_700_000_200.0),
            Value::Real(1_700_000_200.0),
        ],
    ]
}

fn expected_segment_rows() -> Vec<Vec<Value>> {
    vec![
        vec![
            text("task-1"),
            Value::Integer(0),
            Value::Integer(0),
            Value::Integer(499),
            Value::Integer(500),
        ],
        vec![
            text("task-1"),
            Value::Integer(1),
            Value::Integer(500),
            Value::Integer(999),
            Value::Integer(500),
        ],
        vec![
            text("task-2"),
            Value::Integer(0),
            Value::Integer(0),
            null(),
            Value::Integer(0),
        ],
    ]
}

fn expected_task_file_rows() -> Vec<Vec<Value>> {
    vec![vec![
        text("task-1"),
        text("D:/dl/a.bin"),
        text("volume:index"),
    ]]
}

fn temp_db_path(dir: &tempfile::TempDir, name: &str) -> PathBuf {
    dir.path().join(name)
}

#[test]
fn latest_schema_version_equals_migration_count() {
    assert_eq!(
        LATEST_SCHEMA_VERSION, MIGRATION_COUNT as i64,
        "LATEST_SCHEMA_VERSION 必须等于迁移步骤数，否则新增迁移后旧库不会被升级"
    );
    // 编译期检查：本测试集的 v4 fixture 要求当前版本不低于 4。
    const {
        assert!(
            LATEST_SCHEMA_VERSION >= 4,
            "本测试集的 v4 fixture 要求当前版本不低于 4"
        )
    };
}

#[test]
fn v4_database_upgrades_to_latest_without_losing_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir, "v4.db");
    seed_v4_database(&path);

    let db = DownloadDatabase::open(Some(path.clone())).unwrap();

    // 公开读取路径：两行任务、三个分段与一条文件记录都在。
    let tasks = db.load_tasks().unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].id, "task-2");
    assert_eq!(tasks[1].id, "task-1");
    assert_eq!(
        tasks[1].expected_sha256.as_deref(),
        Some("a".repeat(64).as_str())
    );
    assert_eq!(
        tasks[1].referrer.as_deref(),
        Some("https://example.test/page")
    );
    assert_eq!(tasks[0].error.as_deref(), Some("boom"));
    assert_eq!(db.load_segments("task-1").unwrap().len(), 2);
    assert_eq!(
        db.task_file("task-1").unwrap(),
        Some((PathBuf::from("D:/dl/a.bin"), "volume:index".to_string()))
    );
    db.close();

    // 逐列比对原始值，确认升级既没有丢行也没有改写已有列。
    let conn = Connection::open(&path).unwrap();
    assert_eq!(user_version(&conn), LATEST_SCHEMA_VERSION);
    assert_eq!(
        rows(
            &conn,
            &format!("SELECT {TASK_COLUMNS} FROM tasks ORDER BY id")
        ),
        expected_task_rows()
    );
    assert_eq!(
        rows(
            &conn,
            "SELECT task_id, segment_index, start_byte, end_byte, downloaded
             FROM segments ORDER BY task_id, segment_index"
        ),
        expected_segment_rows()
    );
    assert_eq!(
        rows(
            &conn,
            "SELECT task_id, path, identity FROM task_files ORDER BY task_id"
        ),
        expected_task_file_rows()
    );
}

#[test]
fn empty_database_upgrades_to_latest() {
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir, "empty.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA user_version = 0").unwrap();
    }

    let db = DownloadDatabase::open(Some(path.clone())).unwrap();
    assert!(db.load_tasks().unwrap().is_empty());
    db.close();

    let conn = Connection::open(&path).unwrap();
    assert_eq!(user_version(&conn), LATEST_SCHEMA_VERSION);
    let tables = rows(
        &conn,
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name IN
            ('tasks', 'segments', 'task_files') ORDER BY name",
    );
    assert_eq!(
        tables,
        vec![
            vec![text("segments")],
            vec![text("task_files")],
            vec![text("tasks")]
        ]
    );
}

#[test]
fn missing_database_file_is_created_at_latest_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir, "fresh.db");

    let db = DownloadDatabase::open(Some(path.clone())).unwrap();
    assert!(db.load_tasks().unwrap().is_empty());
    db.close();

    let conn = Connection::open(&path).unwrap();
    assert_eq!(user_version(&conn), LATEST_SCHEMA_VERSION);
}

#[test]
fn database_from_future_version_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = temp_db_path(&dir, "future.db");
    let future = LATEST_SCHEMA_VERSION + 1;
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(V4_SCHEMA).unwrap();
        conn.execute_batch(&format!("PRAGMA user_version = {future}"))
            .unwrap();
    }

    let error = match DownloadDatabase::open(Some(path.clone())) {
        Ok(_) => panic!("user_version = {future} 的库不应被当前代码打开"),
        Err(error) => error,
    };
    assert!(
        matches!(
            error,
            StoreError::SchemaTooNew { found, latest } if found == future && latest == LATEST_SCHEMA_VERSION
        ),
        "应返回 SchemaTooNew {{ found: {future}, latest: {LATEST_SCHEMA_VERSION} }}，实际为 {error:?}"
    );

    // 被拒绝的库不能被降级或改写。
    let conn = Connection::open(&path).unwrap();
    assert_eq!(user_version(&conn), future);
}
