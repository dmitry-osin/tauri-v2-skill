use crate::{files::LIMIT, ResultCode};
use rusqlite::{params, Connection, OptionalExtension};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Store {
    db: Connection,
    file: PathBuf,
    sequence: u64,
    pub degraded: bool,
    pub frame_invalid: bool,
    pub volatile: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy)]
pub enum Event {
    Start,
    Open,
    Save,
    Change,
    Error,
    Exit,
}

// This profile must be rooted in trusted, per-user application data.
#[cfg(unix)]
fn restrict(path: &Path, directory: bool) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let meta = path.symlink_metadata()?;
    let valid = if directory {
        meta.is_dir()
    } else {
        meta.is_file() && meta.nlink() == 1
    };
    if !valid || meta.uid() != rustix::process::geteuid().as_raw() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let mode = if directory { 0o700 } else { 0o600 };
    if meta.mode() & 0o7777 != mode {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

pub fn prepare(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(dir)?;
    #[cfg(unix)]
    restrict(dir, true)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if dir.symlink_metadata()?.file_attributes() & 0x400 != 0 {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

fn private_options() -> std::fs::OpenOptions {
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    opts
}

pub fn private_file(path: &Path) -> std::io::Result<std::fs::File> {
    if path.try_exists()? || path.is_symlink() {
        #[cfg(unix)]
        restrict(path, false)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if path.symlink_metadata()?.file_attributes() & 0x400 != 0 {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
        }
    }
    private_options()
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)
}

fn protect_existing(dir: &Path) -> std::io::Result<()> {
    for entry in dir.read_dir()? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("desk.sqlite-")
            || name.starts_with("settings-v") && name.ends_with(".sqlite")
        {
            private_file(&entry.path())?;
        }
        if name == "desk.log" || name == "desk.log.1" {
            // Diagnostics may be unavailable without blocking recovery.
            let _ = private_file(&entry.path());
        }
    }
    Ok(())
}

fn version(db: &Connection) -> ResultCode<i64> {
    db.query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|_| "database")
}

fn integer_key(db: &Connection, table: &str, columns: i64) -> bool {
    let sql = "SELECT count(*)=?2 AND sum(pk>0)=1 AND sum(hidden!=0)=0
               AND sum(pk=1 AND name='id')=1 AND sum(upper(type)='INTEGER')=?2
               FROM pragma_table_xinfo(?1)";
    db.query_row(sql, params![table, columns], |r| r.get(0))
        .unwrap_or(false)
}

fn valid_prefs(db: &Connection) -> bool {
    let sql = "SELECT count(*)=1 AND count(*) FILTER (
               WHERE id IS 1 AND typeof(wrap)='integer' AND wrap IN (0,1))=1 FROM prefs";
    integer_key(db, "prefs", 2) && db.query_row(sql, [], |r| r.get(0)).unwrap_or(false)
}

fn valid_frame(db: &Connection) -> bool {
    integer_key(db, "frame", 5)
        && db.prepare("SELECT x,y,w,h FROM frame WHERE id=1").is_ok()
        && db
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM frame WHERE id IS NOT 1)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false)
}

fn valid_settings(db: &Connection) -> bool {
    valid_prefs(db) && valid_frame(db)
}

fn read_frame(db: &Connection) -> rusqlite::Result<Option<Frame>> {
    db.query_row("SELECT x,y,w,h FROM frame WHERE id=1", [], |r| {
        let f = Frame {
            x: r.get(0)?,
            y: r.get(1)?,
            width: r.get(2)?,
            height: r.get(3)?,
        };
        if f.width == 0 || f.height == 0 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(f)
    })
    .optional()
}

fn validate_layout(db: &Connection, n: i64) -> ResultCode<()> {
    let columns = match n {
        2 => "id,body",
        3 => "id,body,crlf",
        4 => "id,body,crlf,bom",
        _ => return Err("unsupported_schema"),
    };
    // A composite key can have id at position 1 without making id unique.
    let valid: bool = db
        .query_row(
            "SELECT group_concat(name, ',' ORDER BY cid) = ?1
           AND sum(pk > 0) = 1 AND sum(hidden != 0) = 0
           AND sum(pk=1 AND name='id' AND upper(type)='INTEGER') = 1
           AND sum(name='body' AND upper(type)='BLOB') = 1
           AND sum(name='crlf' AND upper(type)='INTEGER' AND [notnull]=0) = ?2
           AND sum(name='bom' AND upper(type)='INTEGER' AND [notnull]=0) = ?3
           FROM pragma_table_xinfo('recovery')",
            params![columns, n >= 3, n == 4],
            |row| row.get(0),
        )
        .map_err(|_| "recovery_invalid")?;
    if !valid {
        return Err("recovery_invalid");
    }
    Ok(())
}

fn read_bom(db: &Connection, n: i64) -> ResultCode<Option<bool>> {
    if n < 4 {
        return Ok(None);
    }
    let marker = db
        .query_row("SELECT bom FROM recovery WHERE id=1", [], |row| {
            row.get::<_, Option<i64>>(0)
        })
        .optional()
        .map_err(|_| "recovery_invalid")?
        .flatten();
    match marker {
        None => Ok(None),
        Some(0) => Ok(Some(false)),
        Some(1) => Ok(Some(true)),
        _ => Err("recovery_invalid"),
    }
}

fn validate_recovery(db: &Connection, n: i64) -> ResultCode<()> {
    validate_layout(db, n)?;
    let invalid: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM recovery LIMIT 1 OFFSET 1)
          OR EXISTS(SELECT 1 FROM recovery
             WHERE id IS NOT 1 OR typeof(body)!='blob' OR length(body)>?1)",
            [LIMIT as i64],
            |r| r.get(0),
        )
        .map_err(|_| "recovery_invalid")?;
    if invalid {
        return Err("recovery_invalid");
    }
    let body: Option<Vec<u8>> = db
        .query_row("SELECT body FROM recovery WHERE id=1", [], |row| row.get(0))
        .optional()
        .map_err(|_| "recovery_invalid")?;
    if let Some(data) = body {
        let marker = read_bom(db, n)?;
        crate::files::decode_draft(&data, marker).map_err(|_| "recovery_invalid")?;
    }
    if n >= 3
        && db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM recovery WHERE crlf IS NOT NULL
                 AND (typeof(crlf) != 'integer' OR crlf NOT IN (0,1)))",
                [],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|_| "recovery_invalid")?
    {
        return Err("recovery_invalid");
    }
    Ok(())
}

fn same_snapshot(left: &Path, right: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let mut a = std::fs::File::open(left)?;
    let mut b = std::fs::File::open(right)?;
    let mut remaining = a.metadata()?.len();
    if remaining != b.metadata()?.len() {
        return Ok(false);
    }
    let mut x = [0u8; 8192];
    let mut y = [0u8; 8192];
    while remaining > 0 {
        let size = remaining.min(x.len() as u64) as usize;
        a.read_exact(&mut x[..size])?;
        b.read_exact(&mut y[..size])?;
        if x[..size] != y[..size] {
            return Ok(false);
        }
        remaining -= size as u64;
    }
    Ok(true)
}

fn already_saved(dir: &Path, prefix: &str, snapshot: &Path) -> std::io::Result<bool> {
    for entry in dir.read_dir()? {
        let file = entry?;
        let name = file.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(prefix)
            && name.ends_with(".sqlite")
            && file.path().file_name() != snapshot.file_name()
            && same_snapshot(snapshot, &file.path())?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn backup(db: &Connection, dir: &Path, n: i64) -> ResultCode<()> {
    let prefix = format!("settings-v{n}-");
    let copy = tempfile::Builder::new()
        .prefix(&prefix)
        .suffix(".sqlite")
        .tempfile_in(dir)
        .map_err(|_| "backup_failed")?;
    db.backup(
        rusqlite::MAIN_DB,
        copy.path(),
        None::<fn(rusqlite::backup::Progress)>,
    )
    .map_err(|_| "backup_failed")?;
    let check =
        Connection::open_with_flags(copy.path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| "backup_failed")?;
    let integrity: String = check
        .query_row("PRAGMA quick_check(1)", [], |r| r.get(0))
        .map_err(|_| "backup_failed")?;
    if integrity != "ok" || version(&check)? != n {
        return Err("backup_failed");
    }
    drop(check);
    if !already_saved(dir, &prefix, copy.path()).map_err(|_| "backup_failed")? {
        copy.as_file().sync_all().map_err(|_| "backup_failed")?;
        copy.keep().map_err(|_| "backup_failed")?;
    }
    Ok(())
}

fn check_source(db: &Connection, n: i64) -> ResultCode<()> {
    if n == 1 && !valid_prefs(db) {
        return Err("migration");
    }
    if matches!(n, 2 | 3) {
        validate_recovery(db, n)?;
    }
    Ok(())
}

fn migrate(db: &mut Connection, dir: &Path) -> ResultCode<()> {
    let n = version(db)?;
    if !(0..=4).contains(&n) {
        return Err("unsupported_schema");
    }
    if n == 4 {
        return validate_recovery(db, n);
    }
    check_source(db, n)?;
    if n > 0 {
        backup(db, dir, n)?;
    }
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|_| "database")?;
    if version(&tx)? != n {
        return Err("migration");
    }
    check_source(&tx, n)?;
    if n == 0 {
        tx.execute_batch("CREATE TABLE prefs (id INTEGER PRIMARY KEY CHECK(id=1), wrap INTEGER NOT NULL CHECK(wrap IN (0,1)));
            INSERT INTO prefs VALUES (1,1);").map_err(|_| "migration")?;
    }
    if n < 2 {
        tx.execute_batch("CREATE TABLE recovery (id INTEGER PRIMARY KEY CHECK(id=1), body BLOB NOT NULL CHECK(length(body)<=1048576));
        CREATE TABLE frame (id INTEGER PRIMARY KEY CHECK(id=1), x INTEGER, y INTEGER, w INTEGER, h INTEGER);").map_err(|_| "migration")?;
    }
    if n < 3 {
        tx.execute_batch("ALTER TABLE recovery ADD COLUMN crlf INTEGER CHECK(crlf IN (0,1));")
            .map_err(|_| "migration")?;
    }
    tx.execute_batch(
        "ALTER TABLE recovery ADD COLUMN bom INTEGER CHECK(bom IN (0,1));
                      PRAGMA user_version=4;",
    )
    .map_err(|_| "migration")?;
    validate_recovery(&tx, 4)?;
    if !valid_settings(&tx) || version(&tx)? != 4 {
        return Err("migration");
    }
    tx.commit().map_err(|_| "migration")
}

impl Store {
    pub fn open(dir: &Path) -> ResultCode<Self> {
        prepare(dir).map_err(|_| "privacy")?;
        protect_existing(dir).map_err(|_| "privacy")?;
        let path = dir.join("desk.sqlite");
        private_file(&path).map_err(|_| "privacy")?;
        let db = Connection::open(path).map_err(|_| "database")?;
        Self::initialize(dir, db, false)
    }

    pub fn memory(dir: &Path) -> ResultCode<Self> {
        Self::initialize(
            dir,
            Connection::open_in_memory().map_err(|_| "database")?,
            true,
        )
    }

    fn initialize(dir: &Path, mut db: Connection, volatile: bool) -> ResultCode<Self> {
        db.busy_timeout(std::time::Duration::from_secs(2))
            .map_err(|_| "database")?;
        db.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL; PRAGMA secure_delete=ON;",
        )
        .map_err(|_| "database")?;
        let n = version(&db)?;
        let degraded = matches!(n, 2..=4) && !valid_settings(&db);
        if degraded {
            validate_recovery(&db, n)?;
            db.execute_batch("PRAGMA query_only=ON;")
                .map_err(|_| "database")?;
        } else {
            migrate(&mut db, dir)?;
        }
        let frame_invalid = read_frame(&db).is_err();
        let mut store = Self {
            db,
            file: dir.join("desk.log"),
            sequence: 0,
            degraded,
            frame_invalid,
            volatile,
        };
        store.wrap()?;
        store.log(Event::Start);
        if frame_invalid {
            store.log(Event::Error);
        }
        Ok(store)
    }

    pub fn restrict_writes(&mut self) -> ResultCode<()> {
        self.db
            .execute_batch("PRAGMA query_only=ON;")
            .map_err(|_| "database")?;
        self.degraded = true;
        Ok(())
    }

    pub fn wrap(&self) -> ResultCode<bool> {
        if self.degraded {
            return Ok(true);
        }
        match self
            .db
            .query_row("SELECT wrap FROM prefs WHERE id=1", [], |r| {
                r.get::<_, i64>(0)
            }) {
            Ok(0) => Ok(false),
            Ok(1) => Ok(true),
            _ => Err("database"),
        }
    }

    pub fn set_wrap(&self, value: bool) -> ResultCode<()> {
        self.update_wrap(value).map_err(|_| "database")
    }

    // SQLite counts trigger and foreign-key effects on this connection as well.
    // The transaction must change exactly one setting row and nothing else.
    fn finish_setting(tx: rusqlite::Transaction<'_>, before: u64) -> rusqlite::Result<()> {
        if tx.total_changes().checked_sub(before) != Some(1) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        tx.commit()
    }

    fn update_wrap(&self, value: bool) -> rusqlite::Result<()> {
        let tx = self.db.unchecked_transaction()?;
        let before = tx.total_changes();
        if !valid_prefs(&tx) || tx.execute("UPDATE prefs SET wrap=?1 WHERE id=1", [value])? != 1 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let stored: i64 = tx.query_row("SELECT wrap FROM prefs WHERE id=1", [], |r| r.get(0))?;
        if !valid_prefs(&tx) || stored != i64::from(value) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Self::finish_setting(tx, before)
    }

    pub fn draft(&self) -> ResultCode<Option<Vec<u8>>> {
        let size = self
            .db
            .query_row("SELECT length(body) FROM recovery WHERE id=1", [], |r| {
                r.get::<_, u32>(0)
            })
            .optional()
            .map_err(|_| "database")?;
        if size.is_some_and(|s| s as usize > LIMIT) {
            return Err("recovery_invalid");
        }
        self.db
            .query_row("SELECT body FROM recovery WHERE id=1", [], |r| r.get(0))
            .optional()
            .map_err(|_| "database")
    }

    pub fn checkpoint(&self, body: Option<&[u8]>) -> ResultCode<()> {
        self.record(body, None)
    }

    pub fn bom(&self) -> ResultCode<Option<bool>> {
        read_bom(&self.db, version(&self.db)?)
    }

    pub fn crlf(&self) -> ResultCode<Option<bool>> {
        if version(&self.db)? == 2 {
            return Ok(None);
        }
        self.db
            .query_row("SELECT crlf FROM recovery WHERE id=1", [], |r| {
                r.get::<_, Option<bool>>(0)
            })
            .optional()
            .map(Option::flatten)
            .map_err(|_| "recovery_invalid")
    }

    pub fn record(&self, body: Option<&[u8]>, crlf: Option<bool>) -> ResultCode<()> {
        self.write_draft(body, crlf, None)
    }

    pub fn write_draft(
        &self,
        body: Option<&[u8]>,
        crlf: Option<bool>,
        bom: Option<bool>,
    ) -> ResultCode<()> {
        self.write_verified(body, crlf, bom)
            .map_err(|_| "recovery_failed")
    }

    fn write_verified(
        &self,
        body: Option<&[u8]>,
        crlf: Option<bool>,
        bom: Option<bool>,
    ) -> rusqlite::Result<()> {
        // Check the final row inside the same transaction, including trigger effects.
        let tx = self.db.unchecked_transaction()?;
        let before = tx.total_changes();
        let verified: bool = if let Some(data) = body {
            let count = tx.execute(
                "INSERT OR REPLACE INTO recovery(id,body,crlf,bom) VALUES(1,?1,?2,?3)",
                params![data, crlf, bom],
            )?;
            count == 1
                && tx.query_row(
                    "SELECT COUNT(*)=1 AND COUNT(*) FILTER (
                    WHERE id=1 AND typeof(body)='blob' AND body IS ?1
                    AND crlf IS ?2 AND typeof(crlf)=typeof(?2)
                    AND bom IS ?3 AND typeof(bom)=typeof(?3))=1 FROM recovery",
                    params![data, crlf, bom],
                    |row| row.get(0),
                )?
        } else {
            tx.execute("DELETE FROM recovery WHERE id=1", [])?;
            tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM recovery)", [], |row| {
                row.get(0)
            })?
        };
        // The direct statement changes one row, or zero for an empty cleanup.
        // Compare with the connection delta to catch writes by triggers.
        if !verified || tx.total_changes().checked_sub(before) != Some(tx.changes()) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        tx.commit()
    }

    pub fn frame(&self) -> Option<Frame> {
        read_frame(&self.db).unwrap_or_default()
    }

    pub fn save_frame(&self, f: Frame) -> ResultCode<()> {
        self.write_frame(f).map_err(|_| "database")
    }

    fn write_frame(&self, f: Frame) -> rusqlite::Result<()> {
        let tx = self.db.unchecked_transaction()?;
        let before = tx.total_changes();
        if !valid_frame(&tx) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let count = tx.execute(
            "INSERT OR REPLACE INTO frame(id,x,y,w,h) VALUES(1,?1,?2,?3,?4)",
            params![f.x, f.y, f.width, f.height],
        )?;
        if count != 1 || !valid_frame(&tx) || read_frame(&tx)? != Some(f) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Self::finish_setting(tx, before)
    }

    pub fn log(&mut self, kind: Event) {
        if self.volatile {
            return;
        }
        self.sequence = self.sequence.saturating_add(1);
        // A logging error must not change the result of a save.
        let _ = append(&self.file, kind, self.sequence);
    }
}

fn append(path: &Path, event: Event, seq: u64) -> std::io::Result<()> {
    if path.metadata().is_ok_and(|m| m.len() >= 65536) {
        let old = path.with_extension("log.1");
        if old.exists() {
            std::fs::remove_file(&old)?;
        }
        std::fs::rename(path, old)?;
    }
    private_file(path)?;
    let mut log = private_options().append(true).open(path)?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    writeln!(
        log,
        "{} {} {:?} seq={}",
        timestamp.as_secs(),
        if event_is_error(event) {
            "WARN"
        } else {
            "INFO"
        },
        event,
        seq
    )
}

fn event_is_error(event: Event) -> bool {
    matches!(event, Event::Error)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrate_old_preferences_and_keep_backup() {
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("desk.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE prefs(id INTEGER PRIMARY KEY,wrap INTEGER);
            INSERT INTO prefs VALUES(1,0); PRAGMA user_version=1;",
        )
        .unwrap();
        drop(db);
        assert!(!Store::open(dir.path()).unwrap().wrap().unwrap());
        let backup = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .find(|f| f.file_name().to_string_lossy().starts_with("settings-v1-"))
            .unwrap();
        let old = Connection::open(backup.path()).unwrap();
        assert_eq!(
            old.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn malformed_v1_keeps_version_one() {
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("desk.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE prefs(id INTEGER PRIMARY KEY,wrap INTEGER); PRAGMA user_version=1;",
        )
        .unwrap();
        assert!(Store::open(dir.path()).is_err());
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert!(db.prepare("SELECT body FROM recovery").is_err());
    }

    #[test]
    fn failed_migration_rolls_back_ddl_and_version() {
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("desk.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE frame(old integer); PRAGMA user_version=1;")
            .unwrap();
        assert!(Store::open(dir.path()).is_err());
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert!(db.prepare("SELECT body FROM recovery").is_err());
        assert!(db.prepare("SELECT old FROM frame").is_ok());
    }

    #[test]
    fn unavailable_log_does_not_break_a_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("desk.log")).unwrap();
        let mut s = Store::open(dir.path()).unwrap();
        s.log(Event::Error);
        s.checkpoint(Some(b"draft")).unwrap();
        assert_eq!(s.draft().unwrap().unwrap(), b"draft");
    }

    #[test]
    fn reject_future_schema() {
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("desk.sqlite")).unwrap();
        db.execute_batch("PRAGMA user_version=42").unwrap();
        assert!(Store::open(dir.path()).is_err());
    }

    #[test]
    fn failed_checkpoint_preserves_previous_draft() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        s.checkpoint(Some(b"keep")).unwrap();
        assert!(s.checkpoint(Some(&vec![0; LIMIT + 1])).is_err());
        assert_eq!(s.draft().unwrap().unwrap(), b"keep");
        s.checkpoint(None).unwrap();
        assert_eq!(s.draft().unwrap(), None);
    }

    #[test]
    fn settings_round_trip_and_log_does_not_contain_user_data() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path()).unwrap();
        s.checkpoint(Some(b"private-sentinel")).unwrap();
        s.set_wrap(false).unwrap();
        let f = Frame {
            x: -600,
            y: 100,
            width: 920,
            height: 500,
        };
        s.save_frame(f).unwrap();
        std::fs::write(&s.file, vec![b'a'; 65536]).unwrap();
        s.log(Event::Error);
        assert!(s.file.with_extension("log.1").exists());
        let text = std::fs::read_to_string(&s.file).unwrap();
        assert!(text.contains("WARN") && !text.contains("sentinel"));
        drop(s);
        let s = Store::open(dir.path()).unwrap();
        assert!(!s.wrap().unwrap());
        assert_eq!(s.frame(), Some(f));
    }
}
#[cfg(test)]
mod recovery_tests {
    use super::*;
    use crate::editor::{Editor, Stamp};
    use std::fs;

    #[test]
    #[cfg(unix)]
    fn both_new_and_legacy_profiles_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("profile");
        let db = dir.join("desk.sqlite");
        let backup = dir.join("settings-v2-example.sqlite");
        let lease = dir.join("desk.lock");
        let log = dir.join("desk.log");
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let store = Store::open(&dir).unwrap();
        store.checkpoint(Some(b"synthetic")).unwrap();
        drop(store);
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&db), 0o600);
        fs::copy(&db, &backup).unwrap();
        fs::write(&lease, []).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        for p in [&db, &backup, &lease, &log] {
            fs::set_permissions(p, fs::Permissions::from_mode(0o644)).unwrap();
        }
        prepare(&dir).unwrap();
        let _lock = private_file(&lease).unwrap();
        assert_eq!(
            Store::open(&dir).unwrap().draft().unwrap().unwrap(),
            b"synthetic"
        );
        assert_eq!(mode(&dir), 0o700);
        for p in [&db, &backup, &lease, &log] {
            assert_eq!(mode(p), 0o600);
        }
    }

    #[cfg(unix)]
    #[test]
    fn linked_database_is_rejected_without_writing() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path().join("original");
        fs::write(&p, b"sentinel").unwrap();
        fs::hard_link(&p, temp.path().join("desk.sqlite")).unwrap();
        assert!(matches!(Store::open(temp.path()), Err("privacy")));
        assert_eq!(fs::read(p).unwrap(), b"sentinel");
    }

    #[test]
    fn session_mode_leaves_existing_checkpoint_alone() {
        let d = tempfile::tempdir().unwrap();
        Store::open(d.path())
            .unwrap()
            .checkpoint(Some(b"old"))
            .unwrap();
        let s = Store::memory(d.path()).unwrap();
        assert!(s.draft().unwrap().is_none());
        s.checkpoint(Some(b"session")).unwrap();
        assert_eq!(
            Store::open(d.path()).unwrap().draft().unwrap().unwrap(),
            b"old"
        );
    }

    #[test]
    fn degraded_settings_keep_the_checkpoint_exportable() {
        for damage in ["DELETE FROM prefs", "DROP TABLE frame"] {
            let d = tempfile::tempdir().unwrap();
            let path = d.path().join("desk.sqlite");
            Store::open(d.path())
                .unwrap()
                .checkpoint(Some(b"keep"))
                .unwrap();
            Connection::open(&path)
                .unwrap()
                .execute_batch(damage)
                .unwrap();
            let original = fs::read(&path).unwrap();
            let mut editor = Editor::new(Store::open(d.path()).unwrap()).unwrap();
            assert!(editor.view().degraded);
            assert_eq!(
                editor.open(editor.view().stamp, None).err(),
                Some("read_only_profile")
            );
            assert!(editor.set_wrap(false, 0).is_err());
            let file = d.path().join("copy.md");
            assert_eq!(
                editor.save(editor.view().stamp, Some(file.clone())).err(),
                Some("read_only_profile")
            );
            let bytes = editor.export_bytes(&editor.view().text).unwrap();
            crate::files::replace(&file, None, &bytes).unwrap();
            assert_eq!(fs::read(file).unwrap(), b"keep");
            drop(editor);
            assert_eq!(fs::read(path).unwrap(), original);
        }
    }

    #[test]
    fn v2_legacy_draft_is_backed_up_before_migration() {
        let d = tempfile::tempdir().unwrap();
        let db = Connection::open(d.path().join("desk.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE prefs(id INTEGER PRIMARY KEY,wrap INTEGER);
          INSERT INTO prefs VALUES(1,1);
          CREATE TABLE frame(id INTEGER PRIMARY KEY,x INTEGER,y INTEGER,w INTEGER,h INTEGER);
          CREATE TABLE recovery(id INTEGER PRIMARY KEY,body BLOB);
          INSERT INTO recovery VALUES(1,X'610D0A62'); PRAGMA user_version=2;",
        )
        .unwrap();
        drop(db);
        let s = Store::open(d.path()).unwrap();
        assert_eq!(version(&s.db).unwrap(), 4);
        assert_eq!(s.crlf().unwrap(), None);
        assert_eq!(s.draft().unwrap().unwrap(), b"a\r\nb");
        assert!(d.path().read_dir().unwrap().flatten().any(|entry| entry
            .file_name()
            .to_string_lossy()
            .starts_with("settings-v2-")));
    }

    #[test]
    fn checkpoint_without_breaks_preserves_bom_and_line_ending() {
        for source in ["a\r\nb", "a\nb", "\u{feff}a\r\nb", "\u{feff}a\nb"] {
            let d = tempfile::tempdir().unwrap();
            let file = d.path().join("document.md");
            fs::write(&file, source).unwrap();
            let mut editor = Editor::new(Store::open(d.path()).unwrap()).unwrap();
            let s = editor.open(Stamp::default(), Some(file)).unwrap().stamp;
            editor.commit(s, "ab".into()).unwrap();
            drop(editor);
            let mut restored = Editor::new(Store::open(d.path()).unwrap()).unwrap();
            let s = restored
                .commit(restored.view().stamp, "a\nb".into())
                .unwrap();
            let copy = d.path().join("copy.md");
            restored.save(s, Some(copy.clone())).unwrap();
            assert_eq!(fs::read_to_string(copy).unwrap(), source);
        }
    }

    #[test]
    fn failed_checkpoint_does_not_block_save_as_or_confirmed_exit() {
        let d = tempfile::tempdir().unwrap();
        let mut editor = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        let s = editor.commit(Stamp::default(), "keep".into()).unwrap();
        editor.store.db.execute_batch("CREATE TRIGGER broken BEFORE INSERT ON recovery BEGIN SELECT RAISE(FAIL,'blocked'); END;
          CREATE TRIGGER cleanup BEFORE DELETE ON recovery BEGIN SELECT RAISE(FAIL,'blocked'); END;").unwrap();
        assert_eq!(editor.commit(s, "new".into()), Err("recovery_failed"));
        let target = d.path().join("copy.md");
        let saved = editor
            .save_current(s, Some(target.clone()), Some("new".into()))
            .unwrap();
        assert_eq!(fs::read(target).unwrap(), b"new");
        assert!(saved.recovery_pending && !saved.dirty);
        assert_eq!(editor.close(saved.stamp), Err("recovery_failed"));
        assert!(!editor.closing);
        editor.finish();
        assert!(editor.closing);
        assert_eq!(editor.store.draft().unwrap().unwrap(), b"keep");
    }

    #[test]
    fn direct_save_enforces_conflicts_limits_and_revision() {
        let d = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        let file = d.path().join("note.md");
        fs::write(&file, "first").unwrap();
        let s = e.open(Stamp::default(), Some(file.clone())).unwrap().stamp;
        assert!(matches!(
            e.save_current(Stamp::default(), None, Some("new".into())),
            Err("stale")
        ));
        assert!(matches!(
            e.save_current(s, None, Some("x".repeat(LIMIT + 1))),
            Err("too_large")
        ));
        fs::write(&file, "outside").unwrap();
        assert!(matches!(
            e.save_current(s, None, Some("new".into())),
            Err("conflict")
        ));
        assert_eq!(fs::read_to_string(file).unwrap(), "outside");
        assert_eq!(e.view().text, "first");
    }
    fn legacy(dir: &Path, layout: &str) {
        let db = Connection::open(dir.join("desk.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE prefs(id INTEGER PRIMARY KEY,wrap INTEGER);
          INSERT INTO prefs VALUES(1,1);
          CREATE TABLE frame(id INTEGER PRIMARY KEY,x INTEGER,y INTEGER,w INTEGER,h INTEGER);
          PRAGMA user_version=2;",
        )
        .unwrap();
        db.execute_batch(layout).unwrap();
    }

    fn copies(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("settings-v")
            })
            .collect()
    }

    #[test]
    fn incomplete_v2_never_commits_or_creates_backups() {
        for layout in [
            "CREATE TABLE recovery(id INTEGER PRIMARY KEY,legacy_body BLOB); INSERT INTO recovery VALUES(1,X'6162');",
            "CREATE TABLE recovery(id INTEGER PRIMARY KEY,body BLOB,crlf INTEGER); INSERT INTO recovery VALUES(1,X'74657374',0);",
            "CREATE TABLE recovery(id INTEGER PRIMARY KEY,body BLOB); INSERT INTO recovery VALUES(1,X'ff');",
            "CREATE TABLE recovery(id INTEGER PRIMARY KEY,body BLOB); INSERT INTO recovery VALUES(1,zeroblob(1048577));",
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path();
            legacy(dir, layout);
            let path = dir.join("desk.sqlite");
            let before = fs::read(&path).unwrap();
            for _ in 0..3 {
                assert!(Store::open(dir).is_err());
                assert_eq!(version(&Connection::open(&path).unwrap()).unwrap(), 2);
                assert_eq!(fs::read(&path).unwrap(), before);
            }
            assert!(copies(dir).is_empty());
        }
    }

    #[test]
    fn malformed_v1_retries_leave_no_copies() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let db = Connection::open(dir.join("desk.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE prefs(id INTEGER PRIMARY KEY,wrap INTEGER); PRAGMA user_version=1;",
        )
        .unwrap();
        for _ in 0..3 {
            assert!(Store::open(dir).is_err());
        }
        assert_eq!(version(&db).unwrap(), 1);
        assert!(copies(dir).is_empty());
    }

    #[test]
    fn backup_reuses_identical_data_and_keeps_different_revisions() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        legacy(dir,"CREATE TABLE recovery(id INTEGER PRIMARY KEY,body BLOB); INSERT INTO recovery VALUES(1,X'61');");
        let db = Connection::open(dir.join("desk.sqlite")).unwrap();
        for _ in 0..3 {
            backup(&db, dir, 2).unwrap();
        }
        assert_eq!(copies(dir).len(), 1);
        db.execute_batch("UPDATE recovery SET body=X'62'").unwrap();
        backup(&db, dir, 2).unwrap();
        let mut drafts: Vec<_> = copies(dir)
            .into_iter()
            .map(|file| {
                let restore = tempfile::tempdir().unwrap();
                fs::copy(file, restore.path().join("desk.sqlite")).unwrap();
                let store = Store::open(restore.path()).unwrap();
                store.draft().unwrap().unwrap()
            })
            .collect();
        drafts.sort();
        assert_eq!(drafts, [b"a".to_vec(), b"b".to_vec()]);
    }

    #[test]
    fn malformed_geometry_is_visible_without_hiding_a_valid_draft() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path()).unwrap();
        assert!(!store.frame_invalid);
        store.checkpoint(Some(b"draft")).unwrap();
        store
            .db
            .execute_batch("INSERT INTO frame VALUES(1,0,0,'broken',-1)")
            .unwrap();
        drop(store);
        let store = Store::open(tmp.path()).unwrap();
        assert!(store.frame_invalid && store.frame().is_none());
        let view = Editor::new(store).unwrap().view();
        assert!(view.frame_invalid);
        assert_eq!(view.text, "draft");
    }
    #[test]
    fn reject_composite_keys_without_touching_any_row() {
        for version in [2, 3] {
            for rows in [0, 1, 2] {
                let d = tempfile::tempdir().unwrap();
                let path = d.path().join("desk.sqlite");
                legacy(
                    d.path(),
                    "CREATE TABLE recovery(id INTEGER,body BLOB,PRIMARY KEY(id,body));",
                );
                let db = Connection::open(&path).unwrap();
                if version == 3 {
                    db.execute_batch(
                        "ALTER TABLE recovery ADD COLUMN crlf INTEGER; PRAGMA user_version=3;",
                    )
                    .unwrap();
                }
                for i in 0..rows {
                    db.execute(
                        "INSERT INTO recovery(id,body) VALUES(1,?1)",
                        [vec![b'A' + i]],
                    )
                    .unwrap();
                }
                drop(db);
                let before = fs::read(&path).unwrap();
                assert_eq!(Store::open(d.path()).err(), Some("recovery_invalid"));
                assert_eq!(fs::read(&path).unwrap(), before);
                assert!(copies(d.path()).is_empty());
            }
        }
    }

    #[test]
    fn supported_v2_reopens_latest_confirmed_text_only() {
        let d = tempfile::tempdir().unwrap();
        legacy(
            d.path(),
            "CREATE TABLE recovery(id INTEGER PRIMARY KEY,body BLOB);",
        );
        let mut editor = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        for text in ["A", "B"] {
            editor.commit(editor.view().stamp, text.into()).unwrap();
        }
        drop(editor);
        let store = Store::open(d.path()).unwrap();
        let count: i64 = store
            .db
            .query_row("SELECT COUNT(*) FROM recovery", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(Editor::new(store).unwrap().view().text, "B");
    }

    fn check_damaged_marker(bytes: &[u8], flag: bool, missing_prefs: bool) {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("desk.sqlite");
        let s = Store::open(d.path()).unwrap();
        s.record(Some(bytes), Some(flag)).unwrap();
        if missing_prefs {
            s.db.execute_batch("DELETE FROM prefs").unwrap();
        }
        drop(s);
        let before = fs::read(&path).unwrap();
        let mut e = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        let v = e.view();
        assert!(e.export_bytes(&v.text).unwrap().as_slice() == bytes);
        assert!(v.degraded && v.format_conflict);
        assert_eq!(e.commit(v.stamp, "other".into()), Err("read_only_profile"));
        assert_eq!(e.export_bytes("other"), Err("read_only_profile"));
        let target = d.path().join("copy.md");
        crate::files::replace(&target, None, &e.export_bytes(&v.text).unwrap()).unwrap();
        assert!(fs::read(target).unwrap() == bytes);
        e.finish_preserving(v.stamp).unwrap();
        drop(e);
        assert!(fs::read(path).unwrap() == before);
    }

    #[test]
    fn preserve_lf_bytes_despite_crlf_marker() {
        check_damaged_marker(b"A\nB", true, true);
        check_damaged_marker(b"\xef\xbb\xbfA\nB", true, false);
    }

    #[test]
    fn preserve_crlf_and_bom_despite_lf_marker() {
        check_damaged_marker(b"\xef\xbb\xbfA\r\nB", false, true);
        check_damaged_marker(b"A\r\nB", false, false);
    }

    #[test]
    fn read_only_export_at_size_limit_never_expands() {
        check_damaged_marker(&b"a\n".repeat(400_000), true, true);
        check_damaged_marker(&b"x\n".repeat(LIMIT / 2), true, false);
    }

    fn marker_layout(affinity: &str) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        legacy(d.path(), &format!("CREATE TABLE recovery(id INTEGER PRIMARY KEY,body BLOB,crlf {affinity}); PRAGMA user_version=3;"));
        d
    }

    #[test]
    fn v3_backup_retains_the_original_marker_interpretation() {
        let d = marker_layout("INTEGER");
        let db = Connection::open(d.path().join("desk.sqlite")).unwrap();
        db.execute_batch("INSERT INTO recovery VALUES(1,x'efbbbf410d0a42',1)")
            .unwrap();
        drop(db);
        let store = Store::open(d.path()).unwrap();
        assert_eq!(version(&store.db).unwrap(), 4);
        assert_eq!(store.bom().unwrap(), None);
        assert_eq!(Editor::new(store).unwrap().view().text, "A\nB");
        let backup = fs::read_dir(d.path())
            .unwrap()
            .flatten()
            .find(|f| f.file_name().to_string_lossy().starts_with("settings-v3-"))
            .unwrap();
        let db = Connection::open(backup.path()).unwrap();
        assert_eq!(version(&db).unwrap(), 3);
        let data: Vec<u8> = db
            .query_row("SELECT body FROM recovery", [], |row| row.get(0))
            .unwrap();
        assert_eq!(data, b"\xef\xbb\xbfA\r\nB");
    }

    #[test]
    fn invalid_bom_metadata_is_rejected_before_writing() {
        for marker in ["1", "2", "x'30'", "1.5"] {
            let d = marker_layout("INTEGER");
            let path = d.path().join("desk.sqlite");
            let db = Connection::open(&path).unwrap();
            db.execute_batch(&format!(
                "ALTER TABLE recovery ADD COLUMN bom INTEGER;
                INSERT INTO recovery VALUES(1,x'41',0,{marker}); PRAGMA user_version=4;"
            ))
            .unwrap();
            drop(db);
            let before = fs::read(&path).unwrap();
            assert_eq!(Store::open(d.path()).err(), Some("recovery_invalid"));
            assert_eq!(fs::read(path).unwrap(), before);
        }
    }

    #[test]
    fn integer_marker_round_trip() {
        let d = marker_layout("INTEGER");
        let mut editor = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        editor
            .commit(Stamp::default(), "typed draft".into())
            .unwrap();
        drop(editor);
        let reopened = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        assert_eq!(reopened.view().text, "typed draft");
    }

    fn reject_layout(affinity: &str) {
        let d = marker_layout(affinity);
        let db_path = d.path().join("desk.sqlite");
        let before = fs::read(&db_path).unwrap();
        assert_eq!(Store::open(d.path()).err(), Some("recovery_invalid"));
        assert_eq!(fs::read(db_path).unwrap(), before);
    }

    #[test]
    fn rejects_text_marker_before_first_write() {
        reject_layout("TEXT");
    }

    #[test]
    fn rejects_real_marker_before_first_write() {
        reject_layout("REAL");
    }

    #[test]
    fn marker_must_be_nullable_and_integral() {
        reject_layout("INTEGER NOT NULL");
        for marker in ["1.25", "x'30'", "'unknown'", "2"] {
            let d = marker_layout("INTEGER");
            let db = Connection::open(d.path().join("desk.sqlite")).unwrap();
            db.execute_batch(&format!("INSERT INTO recovery VALUES(1,x'41',{marker})"))
                .unwrap();
            drop(db);
            assert_eq!(Store::open(d.path()).err(), Some("recovery_invalid"));
        }
    }

    fn altered_store(trigger: &str) -> (tempfile::TempDir, Editor) {
        let d = marker_layout("INTEGER");
        let db = Connection::open(d.path().join("desk.sqlite")).unwrap();
        db.execute_batch("INSERT INTO recovery VALUES(1,x'41',0);")
            .unwrap();
        db.execute_batch(trigger).unwrap();
        drop(db);
        let editor = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        (d, editor)
    }

    fn failed_write(trigger: &str) {
        let (d, mut editor) = altered_store(trigger);
        let before = editor.view().stamp;
        assert_eq!(editor.commit(before, "B".into()), Err("recovery_failed"));
        assert_eq!(editor.view().stamp, before);
        assert_eq!(editor.view().text, "A");
        drop(editor);
        assert_eq!(
            Store::open(d.path()).unwrap().draft().unwrap().unwrap(),
            b"A"
        );
    }

    #[test]
    fn ignored_insert_never_advances_revision() {
        failed_write(
            "CREATE TRIGGER skip_change BEFORE INSERT ON recovery BEGIN SELECT RAISE(IGNORE); END;",
        );
    }

    #[test]
    fn changed_data_rolls_back_even_after_reported_insert() {
        failed_write("CREATE TRIGGER rewrite AFTER INSERT ON recovery BEGIN UPDATE recovery SET body=x'43'; END;");
        failed_write("CREATE TRIGGER rewrite AFTER INSERT ON recovery BEGIN UPDATE recovery SET crlf=1; END;");
    }

    #[test]
    fn empty_cleanup_is_allowed_but_ignored_delete_is_reported() {
        let (d, mut editor) = altered_store(
            "CREATE TRIGGER skip_delete BEFORE DELETE ON recovery BEGIN SELECT RAISE(IGNORE); END;",
        );
        let target = d.path().join("copy.md");
        let saved = editor
            .save_current(Stamp::default(), Some(target.clone()), Some("B".into()))
            .unwrap();
        assert!(saved.recovery_pending);
        assert_eq!(fs::read(target).unwrap(), b"B");
        assert_eq!(editor.store.draft().unwrap().unwrap(), b"A");
        assert_eq!(editor.close(saved.stamp), Err("recovery_failed"));
        assert!(!editor.closing);
        editor
            .store
            .db
            .execute_batch("DROP TRIGGER skip_delete")
            .unwrap();
        editor.store.checkpoint(None).unwrap();
        editor.store.checkpoint(None).unwrap();
        assert_eq!(editor.store.draft().unwrap(), None);
    }
}

#[cfg(test)]
mod settings_checks {
    use super::*;

    fn prefs(dir: &std::path::Path) -> Vec<i64> {
        let c = Connection::open(dir.join("desk.sqlite")).unwrap();
        let mut stmt = c.prepare("SELECT wrap FROM prefs ORDER BY rowid").unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
    }

    #[test]
    fn settings_duplicate_prefs_never_mutate_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("desk.sqlite");
        let store = Store::open(dir.path()).unwrap();
        store.checkpoint(Some(b"safe")).unwrap();
        drop(store);
        Connection::open(&file)
            .unwrap()
            .execute_batch(
                "DROP TABLE prefs;
         CREATE TABLE prefs(id INTEGER, wrap INTEGER);
         INSERT INTO prefs VALUES (1,1),(1,0);",
            )
            .unwrap();
        let before = prefs(dir.path());
        if let Ok(store) = Store::open(dir.path()) {
            let result = store.set_wrap(false);
            assert!(store.degraded);
            assert!(result.is_err());
            assert_eq!(store.draft().unwrap().unwrap(), b"safe");
        }
        assert_eq!(prefs(dir.path()), before);
    }

    fn frame(reordered: bool) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("desk.sqlite");
        drop(Store::open(dir.path()).unwrap());
        if reordered {
            Connection::open(&file)
                .unwrap()
                .execute_batch(
                    "DROP TABLE frame;
             CREATE TABLE frame(id INTEGER PRIMARY KEY,y INTEGER,x INTEGER,h INTEGER,w INTEGER);",
                )
                .unwrap();
        }
        let store = Store::open(dir.path()).unwrap();
        let expected = Frame {
            x: 40,
            y: 90,
            width: 960,
            height: 600,
        };
        store.save_frame(expected).unwrap();
        assert_eq!(store.frame(), Some(expected));
    }

    #[test]
    fn settings_frame_control() {
        frame(false)
    }

    #[test]
    fn settings_frame_columns() {
        frame(true)
    }

    #[test]
    fn checkpoints_leave_settings_and_geometry_unchanged() {
        for (target, initial) in [("INSERT", false), ("INSERT", true), ("DELETE", true)] {
            for effect in ["UPDATE prefs SET wrap=1-wrap", "DELETE FROM frame"] {
                let dir = tempfile::tempdir().unwrap();
                let store = Store::open(dir.path()).unwrap();
                let frame = Frame {
                    x: 1,
                    y: 2,
                    width: 640,
                    height: 480,
                };
                store.save_frame(frame).unwrap();
                let old = initial.then_some(&b"old"[..]);
                store.record(old, Some(true)).unwrap();
                store
                    .db
                    .execute_batch(&format!(
                    "CREATE TRIGGER side_effect AFTER {target} ON recovery BEGIN {effect}; END;"
                ))
                    .unwrap();
                let next = (target == "INSERT").then_some(&b"next"[..]);
                assert_eq!(store.record(next, Some(false)), Err("recovery_failed"));
                drop(store);
                let reopened = Store::open(dir.path()).unwrap();
                assert!(reopened.wrap().unwrap());
                assert_eq!(reopened.frame(), Some(frame));
                assert_eq!(reopened.draft().unwrap().as_deref(), old);
                assert_eq!(reopened.crlf().unwrap(), initial.then_some(true));
            }
        }
    }

    #[test]
    fn empty_cleanup_and_replacement_are_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        for body in [None, Some(&b"old"[..]), Some(&b"new"[..]), None, None] {
            store.checkpoint(body).unwrap();
            assert_eq!(store.draft().unwrap().as_deref(), body);
        }
    }

    #[test]
    fn settings_cannot_delete_or_replace_recovery() {
        for target in ["UPDATE OF wrap ON prefs", "INSERT ON frame"] {
            for effect in [
                "DELETE FROM recovery",
                "UPDATE recovery SET body=x'78'",
                "UPDATE recovery SET crlf=0",
            ] {
                let dir = tempfile::tempdir().unwrap();
                let store = Store::open(dir.path()).unwrap();
                store.record(Some(b"draft"), Some(true)).unwrap();
                store
                    .db
                    .execute_batch(&format!(
                        "CREATE TRIGGER unexpected AFTER {target} BEGIN {effect}; END;"
                    ))
                    .unwrap();
                let result = if target.ends_with("prefs") {
                    store.set_wrap(false)
                } else {
                    store.save_frame(Frame {
                        x: 2,
                        y: 3,
                        width: 640,
                        height: 480,
                    })
                };
                assert!(result.is_err());
                drop(store);
                let reopened = Store::open(dir.path()).unwrap();
                assert!(reopened.wrap().unwrap());
                assert_eq!(reopened.frame(), None);
                assert_eq!(reopened.draft().unwrap().unwrap(), b"draft");
                assert_eq!(reopened.crlf().unwrap(), Some(true));
            }
        }
    }

    #[test]
    fn repeated_settings_writes_keep_the_same_draft() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store.record(Some(b"draft"), Some(false)).unwrap();
        for x in [1, 2, 2] {
            store.set_wrap(x == 1).unwrap();
            store
                .save_frame(Frame {
                    x,
                    y: 0,
                    width: 640,
                    height: 480,
                })
                .unwrap();
        }
        assert_eq!(store.draft().unwrap().unwrap(), b"draft");
    }

    #[test]
    fn altered_wrap_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        s.db.execute_batch(
            "CREATE TRIGGER alter_wrap AFTER UPDATE ON prefs
        BEGIN DELETE FROM prefs; END;",
        )
        .unwrap();
        assert!(s.set_wrap(false).is_err());
        assert!(s.wrap().unwrap());
    }

    #[test]
    fn ignored_frame_does_not_report_success() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        s.db.execute_batch(
            "CREATE TRIGGER skip_frame BEFORE INSERT ON frame
        BEGIN SELECT RAISE(IGNORE); END;",
        )
        .unwrap();
        assert!(s
            .save_frame(Frame {
                x: -1,
                y: 0,
                width: 640,
                height: 480
            })
            .is_err());
        assert!(s.frame().is_none());
    }
}
