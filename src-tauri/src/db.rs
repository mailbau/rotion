//! SQLite schema and queries. Credentials are stored encrypted; this module only
//! moves blobs around and calls into `vault` with a key the caller provides.

use crate::vault::{self, Kdf, Key};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub type R<T> = Result<T, String>;

pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

/// Each entry runs once, in order; `PRAGMA user_version` remembers how far we got.
/// Never edit an entry that has shipped — append a new one.
const MIGRATIONS: &[&str] = &[r#"
CREATE TABLE categories(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK (kind IN ('note','cred')),
  name TEXT NOT NULL,
  parent_id INTEGER REFERENCES categories(id) ON DELETE CASCADE
);
CREATE TABLE notes(
  id INTEGER PRIMARY KEY,
  category_id INTEGER REFERENCES categories(id) ON DELETE SET NULL,
  title TEXT NOT NULL DEFAULT '',
  body TEXT NOT NULL DEFAULT '',
  plain TEXT NOT NULL DEFAULT '',
  pinned INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  deleted_at INTEGER
);
CREATE VIRTUAL TABLE notes_fts USING fts5(title, plain, content='notes', content_rowid='id');
CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
  INSERT INTO notes_fts(rowid, title, plain) VALUES (new.id, new.title, new.plain);
END;
CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
  INSERT INTO notes_fts(notes_fts, rowid, title, plain) VALUES ('delete', old.id, old.title, old.plain);
END;
CREATE TRIGGER notes_au AFTER UPDATE OF title, plain ON notes BEGIN
  INSERT INTO notes_fts(notes_fts, rowid, title, plain) VALUES ('delete', old.id, old.title, old.plain);
  INSERT INTO notes_fts(rowid, title, plain) VALUES (new.id, new.title, new.plain);
END;
CREATE TABLE images(
  id INTEGER PRIMARY KEY,
  note_id INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  mime TEXT NOT NULL,
  data BLOB NOT NULL
);
CREATE TABLE creds(
  id INTEGER PRIMARY KEY,
  category_id INTEGER REFERENCES categories(id) ON DELETE SET NULL,
  name TEXT NOT NULL,
  target TEXT NOT NULL DEFAULT '',
  username BLOB NOT NULL,
  password BLOB NOT NULL,
  notes BLOB NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  deleted_at INTEGER
);
CREATE TABLE meta(key TEXT PRIMARY KEY, value BLOB NOT NULL);
"#];

pub fn open(path: &std::path::Path) -> R<Connection> {
    let mut conn = Connection::open(path).map_err(err)?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;").map_err(err)?;
    migrate(&mut conn)?;
    Ok(conn)
}

pub fn migrate(conn: &mut Connection) -> R<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(err)?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction().map_err(err)?;
        tx.execute_batch(sql).map_err(err)?;
        tx.pragma_update(None, "user_version", i as i64 + 1).map_err(err)?;
        tx.commit().map_err(err)?;
    }
    Ok(())
}

// ---------- categories ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    id: i64,
    name: String,
    parent_id: Option<i64>,
}

pub fn list_categories(conn: &Connection, kind: &str) -> R<Vec<Category>> {
    let mut st = conn
        .prepare("SELECT id, name, parent_id FROM categories WHERE kind = ?1 ORDER BY name COLLATE NOCASE")
        .map_err(err)?;
    let rows = st
        .query_map([kind], |r| Ok(Category { id: r.get(0)?, name: r.get(1)?, parent_id: r.get(2)? }))
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn create_category(conn: &Connection, kind: &str, name: &str, parent_id: Option<i64>) -> R<i64> {
    conn.execute("INSERT INTO categories(kind, name, parent_id) VALUES (?1, ?2, ?3)", params![kind, name.trim(), parent_id])
        .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_category(conn: &Connection, id: i64, name: &str) -> R<()> {
    conn.execute("UPDATE categories SET name = ?2 WHERE id = ?1", params![id, name.trim()]).map_err(err)?;
    Ok(())
}

pub fn move_category(conn: &Connection, id: i64, parent_id: Option<i64>) -> R<()> {
    if let Some(p) = parent_id {
        // Refuse to move a folder into itself or one of its own descendants.
        let cycle: bool = conn
            .query_row(
                "WITH RECURSIVE d(id) AS (SELECT ?1 UNION SELECT c.id FROM categories c JOIN d ON c.parent_id = d.id)
                 SELECT EXISTS(SELECT 1 FROM d WHERE id = ?2)",
                params![id, p],
                |r| r.get(0),
            )
            .map_err(err)?;
        if cycle {
            return Err("Can't move a folder inside itself".into());
        }
    }
    conn.execute("UPDATE categories SET parent_id = ?2 WHERE id = ?1", params![id, parent_id]).map_err(err)?;
    Ok(())
}

/// Deleting a folder never deletes content: its subfolders and items move up to its parent.
pub fn delete_category(conn: &mut Connection, id: i64) -> R<()> {
    let tx = conn.transaction().map_err(err)?;
    let parent: Option<i64> = tx
        .query_row("SELECT parent_id FROM categories WHERE id = ?1", [id], |r| r.get(0))
        .map_err(err)?;
    tx.execute("UPDATE categories SET parent_id = ?2 WHERE parent_id = ?1", params![id, parent]).map_err(err)?;
    tx.execute("UPDATE notes SET category_id = ?2 WHERE category_id = ?1", params![id, parent]).map_err(err)?;
    tx.execute("UPDATE creds SET category_id = ?2 WHERE category_id = ?1", params![id, parent]).map_err(err)?;
    tx.execute("DELETE FROM categories WHERE id = ?1", [id]).map_err(err)?;
    tx.commit().map_err(err)
}

// ---------- notes ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteSummary {
    id: i64,
    title: String,
    category_id: Option<i64>,
    pinned: bool,
    updated_at: i64,
    excerpt: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    id: i64,
    title: String,
    body: String,
    plain: String,
    category_id: Option<i64>,
    pinned: bool,
    created_at: i64,
    updated_at: i64,
    deleted_at: Option<i64>,
}

fn summary(r: &rusqlite::Row) -> rusqlite::Result<NoteSummary> {
    Ok(NoteSummary {
        id: r.get(0)?,
        title: r.get(1)?,
        category_id: r.get(2)?,
        pinned: r.get(3)?,
        updated_at: r.get(4)?,
        excerpt: r.get(5)?,
    })
}

pub fn list_notes(conn: &Connection) -> R<Vec<NoteSummary>> {
    let mut st = conn
        .prepare(
            "SELECT id, title, category_id, pinned, updated_at, substr(plain, 1, 160) FROM notes
             WHERE deleted_at IS NULL ORDER BY pinned DESC, updated_at DESC",
        )
        .map_err(err)?;
    let rows = st.query_map([], summary).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Each word becomes a quoted prefix term, so user input can't break FTS5 query syntax.
fn fts_query(q: &str) -> String {
    q.split_whitespace().map(|w| format!("\"{}\"*", w.replace('"', "\"\""))).collect::<Vec<_>>().join(" ")
}

/// Excerpt marks matches with \u{1}…\u{2}; the UI escapes the text, then turns those into <mark>.
pub fn search_notes(conn: &Connection, q: &str) -> R<Vec<NoteSummary>> {
    let q = fts_query(q);
    if q.is_empty() {
        return list_notes(conn);
    }
    let mut st = conn
        .prepare(
            "SELECT n.id, n.title, n.category_id, n.pinned, n.updated_at,
                    snippet(notes_fts, 1, char(1), char(2), '…', 16)
             FROM notes_fts JOIN notes n ON n.id = notes_fts.rowid
             WHERE notes_fts MATCH ?1 AND n.deleted_at IS NULL
             ORDER BY rank LIMIT 100",
        )
        .map_err(err)?;
    let rows = st.query_map([q], summary).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn get_note(conn: &Connection, id: i64) -> R<Note> {
    conn.query_row(
        "SELECT id, title, body, plain, category_id, pinned, created_at, updated_at, deleted_at FROM notes WHERE id = ?1",
        [id],
        |r| {
            Ok(Note {
                id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?,
                plain: r.get(3)?,
                category_id: r.get(4)?,
                pinned: r.get(5)?,
                created_at: r.get(6)?,
                updated_at: r.get(7)?,
                deleted_at: r.get(8)?,
            })
        },
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "Note not found".into())
}

pub fn create_note(conn: &Connection, category_id: Option<i64>) -> R<i64> {
    let t = now();
    conn.execute("INSERT INTO notes(category_id, created_at, updated_at) VALUES (?1, ?2, ?2)", params![category_id, t])
        .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

pub fn update_note(conn: &Connection, id: i64, title: &str, body: &str, plain: &str) -> R<i64> {
    let t = now();
    conn.execute(
        "UPDATE notes SET title = ?2, body = ?3, plain = ?4, updated_at = ?5 WHERE id = ?1",
        params![id, title, body, plain, t],
    )
    .map_err(err)?;
    Ok(t)
}

pub fn set_note_category(conn: &Connection, id: i64, category_id: Option<i64>) -> R<()> {
    conn.execute("UPDATE notes SET category_id = ?2 WHERE id = ?1", params![id, category_id]).map_err(err)?;
    Ok(())
}

pub fn set_note_pinned(conn: &Connection, id: i64, pinned: bool) -> R<()> {
    conn.execute("UPDATE notes SET pinned = ?2 WHERE id = ?1", params![id, pinned]).map_err(err)?;
    Ok(())
}

pub fn save_image(conn: &Connection, note_id: i64, mime: &str, data: &[u8]) -> R<i64> {
    conn.execute("INSERT INTO images(note_id, mime, data) VALUES (?1, ?2, ?3)", params![note_id, mime, data])
        .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

// ponytail: images removed from a note's text stay in the DB until the note is purged from trash;
// add a sweep of unreferenced images if the DB grows noticeably.
pub fn get_image(conn: &Connection, id: i64) -> R<(String, Vec<u8>)> {
    conn.query_row("SELECT mime, data FROM images WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)
}

// ---------- trash (shared by notes and creds) ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    kind: String,
    id: i64,
    title: String,
    deleted_at: i64,
}

fn table(kind: &str) -> R<&'static str> {
    match kind {
        "note" => Ok("notes"),
        "cred" => Ok("creds"),
        _ => Err(format!("unknown kind {kind}")),
    }
}

pub fn trash(conn: &Connection, kind: &str, id: i64) -> R<()> {
    conn.execute(&format!("UPDATE {} SET deleted_at = ?2 WHERE id = ?1", table(kind)?), params![id, now()])
        .map_err(err)?;
    Ok(())
}

pub fn restore(conn: &Connection, kind: &str, id: i64) -> R<()> {
    conn.execute(&format!("UPDATE {} SET deleted_at = NULL WHERE id = ?1", table(kind)?), [id]).map_err(err)?;
    Ok(())
}

pub fn purge(conn: &Connection, kind: &str, id: i64) -> R<()> {
    conn.execute(&format!("DELETE FROM {} WHERE id = ?1 AND deleted_at IS NOT NULL", table(kind)?), [id])
        .map_err(err)?;
    Ok(())
}

pub fn empty_trash(conn: &Connection) -> R<()> {
    conn.execute_batch(
        "DELETE FROM notes WHERE deleted_at IS NOT NULL; DELETE FROM creds WHERE deleted_at IS NOT NULL;",
    )
    .map_err(err)
}

pub fn list_trash(conn: &Connection) -> R<Vec<TrashItem>> {
    let mut st = conn
        .prepare(
            "SELECT 'note', id, title, deleted_at FROM notes WHERE deleted_at IS NOT NULL
             UNION ALL
             SELECT 'cred', id, name, deleted_at FROM creds WHERE deleted_at IS NOT NULL
             ORDER BY 4 DESC",
        )
        .map_err(err)?;
    let rows = st
        .query_map([], |r| Ok(TrashItem { kind: r.get(0)?, id: r.get(1)?, title: r.get(2)?, deleted_at: r.get(3)? }))
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

// ---------- vault meta ----------

fn meta_get(conn: &Connection, key: &str) -> R<Option<Vec<u8>>> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional().map_err(err)
}

fn meta_set(conn: &Connection, key: &str, value: &[u8]) -> R<()> {
    conn.execute("INSERT OR REPLACE INTO meta(key, value) VALUES (?1, ?2)", params![key, value]).map_err(err)?;
    Ok(())
}

pub fn vault_initialized(conn: &Connection) -> R<bool> {
    Ok(meta_get(conn, "verifier")?.is_some())
}

pub fn load_kdf(conn: &Connection) -> R<Kdf> {
    let salt = meta_get(conn, "kdf_salt")?.ok_or("Vault is not set up")?;
    let p = meta_get(conn, "kdf_params")?.ok_or("Vault is not set up")?;
    let p = String::from_utf8(p).map_err(err)?;
    let n: Vec<u32> = p.split(':').map(|x| x.parse().map_err(err)).collect::<R<_>>()?;
    Ok(Kdf { salt: salt.try_into().map_err(|_| "bad salt")?, m_kib: n[0], t: n[1], p: n[2] })
}

fn store_kdf(conn: &Connection, kdf: &Kdf, key: &Key) -> R<()> {
    meta_set(conn, "kdf_salt", &kdf.salt)?;
    meta_set(conn, "kdf_params", format!("{}:{}:{}", kdf.m_kib, kdf.t, kdf.p).as_bytes())?;
    meta_set(conn, "verifier", &vault::encrypt(key, vault::VERIFIER))
}

pub fn setup_vault(conn: &Connection, kdf: &Kdf, key: &Key) -> R<()> {
    if vault_initialized(conn)? {
        return Err("Vault is already set up".into());
    }
    store_kdf(conn, kdf, key)
}

pub fn check_key(conn: &Connection, key: &Key) -> R<()> {
    let v = meta_get(conn, "verifier")?.ok_or("Vault is not set up")?;
    match vault::decrypt(key, &v) {
        Ok(p) if p.as_slice() == vault::VERIFIER => Ok(()),
        _ => Err("Wrong master password".into()),
    }
}

/// Re-encrypts every credential with the new key in one transaction: all or nothing.
pub fn rekey(conn: &mut Connection, old: &Key, kdf: &Kdf, new: &Key) -> R<()> {
    check_key(conn, old)?;
    let tx = conn.transaction().map_err(err)?;
    let rows: Vec<(i64, Vec<u8>, Vec<u8>, Vec<u8>)> = {
        let mut st = tx.prepare("SELECT id, username, password, notes FROM creds").map_err(err)?;
        let it = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?;
        it.collect::<Result<_, _>>().map_err(err)?
    };
    for (id, u, p, n) in rows {
        let re = |b: &[u8]| -> R<Vec<u8>> { Ok(vault::encrypt(new, &vault::decrypt(old, b)?)) };
        tx.execute(
            "UPDATE creds SET username = ?2, password = ?3, notes = ?4 WHERE id = ?1",
            params![id, re(&u)?, re(&p)?, re(&n)?],
        )
        .map_err(err)?;
    }
    store_kdf(&tx, kdf, new)?;
    tx.commit().map_err(err)
}

// ---------- creds ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredSummary {
    id: i64,
    name: String,
    target: String,
    username: String,
    category_id: Option<i64>,
    updated_at: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredInput {
    pub name: String,
    pub target: String,
    pub username: String,
    pub password: String,
    pub notes: String,
    pub category_id: Option<i64>,
}

pub fn list_creds(conn: &Connection, key: &Key) -> R<Vec<CredSummary>> {
    let mut st = conn
        .prepare(
            "SELECT id, name, target, username, category_id, updated_at FROM creds
             WHERE deleted_at IS NULL ORDER BY name COLLATE NOCASE",
        )
        .map_err(err)?;
    let rows = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, Vec<u8>>(3)?, r.get(4)?, r.get(5)?)))
        .map_err(err)?;
    rows.map(|row| {
        let (id, name, target, u, category_id, updated_at) = row.map_err(err)?;
        Ok(CredSummary { id, name, target, username: vault::decrypt_str(key, &u)?, category_id, updated_at })
    })
    .collect()
}

pub fn get_cred(conn: &Connection, key: &Key, id: i64) -> R<CredInput> {
    let (name, target, u, p, n, category_id): (String, String, Vec<u8>, Vec<u8>, Vec<u8>, Option<i64>) = conn
        .query_row(
            "SELECT name, target, username, password, notes, category_id FROM creds WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .map_err(err)?;
    Ok(CredInput {
        name,
        target,
        username: vault::decrypt_str(key, &u)?,
        password: vault::decrypt_str(key, &p)?,
        notes: vault::decrypt_str(key, &n)?,
        category_id,
    })
}

pub fn get_cred_field(conn: &Connection, key: &Key, id: i64, field: &str) -> R<String> {
    let col = match field {
        "username" => "username",
        "password" => "password",
        _ => return Err("unknown field".into()),
    };
    let blob: Vec<u8> =
        conn.query_row(&format!("SELECT {col} FROM creds WHERE id = ?1"), [id], |r| r.get(0)).map_err(err)?;
    vault::decrypt_str(key, &blob)
}

pub fn save_cred(conn: &Connection, key: &Key, id: Option<i64>, c: &CredInput) -> R<i64> {
    let t = now();
    let (u, p, n) = (vault::encrypt_str(key, &c.username), vault::encrypt_str(key, &c.password), vault::encrypt_str(key, &c.notes));
    match id {
        Some(id) => {
            conn.execute(
                "UPDATE creds SET name=?2, target=?3, username=?4, password=?5, notes=?6, category_id=?7, updated_at=?8 WHERE id=?1",
                params![id, c.name.trim(), c.target.trim(), u, p, n, c.category_id, t],
            )
            .map_err(err)?;
            Ok(id)
        }
        None => {
            conn.execute(
                "INSERT INTO creds(name, target, username, password, notes, category_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                params![c.name.trim(), c.target.trim(), u, p, n, c.category_id, t],
            )
            .map_err(err)?;
            Ok(conn.last_insert_rowid())
        }
    }
}

pub fn set_cred_category(conn: &Connection, id: i64, category_id: Option<i64>) -> R<()> {
    conn.execute("UPDATE creds SET category_id = ?2 WHERE id = ?1", params![id, category_id]).map_err(err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        migrate(&mut c).unwrap();
        c
    }

    fn fast_kdf() -> Kdf {
        Kdf { m_kib: 64, t: 1, ..Kdf::fresh() }
    }

    #[test]
    fn notes_crud_search_trash() {
        let c = mem();
        let id = create_note(&c, None).unwrap();
        update_note(&c, id, "Groceries", "<p>buy apples</p>", "buy apples").unwrap();
        assert_eq!(get_note(&c, id).unwrap().title, "Groceries");
        assert_eq!(search_notes(&c, "app").unwrap().len(), 1);
        assert_eq!(search_notes(&c, "\"weird (syntax").unwrap().len(), 0); // no FTS error
        trash(&c, "note", id).unwrap();
        assert!(search_notes(&c, "apples").unwrap().is_empty());
        assert!(list_notes(&c).unwrap().is_empty());
        assert_eq!(list_trash(&c).unwrap().len(), 1);
        restore(&c, "note", id).unwrap();
        assert_eq!(list_notes(&c).unwrap().len(), 1);
        purge(&c, "note", id).unwrap(); // not in trash -> no-op
        assert_eq!(list_notes(&c).unwrap().len(), 1);
        trash(&c, "note", id).unwrap();
        empty_trash(&c).unwrap();
        assert!(get_note(&c, id).is_err());
    }

    #[test]
    fn images_follow_note() {
        let c = mem();
        let n = create_note(&c, None).unwrap();
        let img = save_image(&c, n, "image/png", &[1, 2, 3]).unwrap();
        assert_eq!(get_image(&c, img).unwrap().1, vec![1, 2, 3]);
        trash(&c, "note", n).unwrap();
        purge(&c, "note", n).unwrap();
        assert!(get_image(&c, img).is_err());
    }

    #[test]
    fn category_tree_rules() {
        let mut c = mem();
        let a = create_category(&c, "note", "A", None).unwrap();
        let b = create_category(&c, "note", "B", Some(a)).unwrap();
        let cc = create_category(&c, "note", "C", Some(b)).unwrap();
        assert!(move_category(&c, a, Some(cc)).is_err()); // cycle
        assert!(move_category(&c, a, Some(a)).is_err());
        let n = create_note(&c, Some(b)).unwrap();
        delete_category(&mut c, b).unwrap();
        // note and child folder move up to A
        assert_eq!(get_note(&c, n).unwrap().category_id, Some(a));
        let cats = list_categories(&c, "note").unwrap();
        assert_eq!(cats.iter().find(|x| x.id == cc).unwrap().parent_id, Some(a));
        assert!(list_categories(&c, "cred").unwrap().is_empty());
    }

    #[test]
    fn vault_flow_and_rekey() {
        let mut c = mem();
        let kdf = fast_kdf();
        let key = vault::derive("old", &kdf).unwrap();
        setup_vault(&c, &kdf, &key).unwrap();
        assert!(setup_vault(&c, &kdf, &key).is_err());
        let input = CredInput {
            name: "Router".into(),
            target: "192.168.1.1".into(),
            username: "admin".into(),
            password: "p@ss".into(),
            notes: "".into(),
            category_id: None,
        };
        let id = save_cred(&c, &key, None, &input).unwrap();
        assert_eq!(list_creds(&c, &key).unwrap()[0].username, "admin");
        assert_eq!(get_cred_field(&c, &key, id, "password").unwrap(), "p@ss");

        // password not stored in plaintext anywhere in the row
        let raw: Vec<u8> = c.query_row("SELECT password FROM creds", [], |r| r.get(0)).unwrap();
        assert!(!raw.windows(4).any(|w| w == b"p@ss"));

        let kdf2 = fast_kdf();
        let key2 = vault::derive("new", &kdf2).unwrap();
        assert!(rekey(&mut c, &key2, &kdf2, &key2).is_err()); // wrong old key
        rekey(&mut c, &key, &kdf2, &key2).unwrap();
        assert!(check_key(&c, &key).is_err());
        let loaded = load_kdf(&c).unwrap();
        assert_eq!(*vault::derive("new", &loaded).unwrap(), *key2);
        assert_eq!(get_cred(&c, &key2, id).unwrap().password, "p@ss");
    }
}
