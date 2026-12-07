mod db;
mod vault;

use db::{err, CredInput, R};
use rusqlite::Connection;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State, WindowEvent};
use zeroize::Zeroizing;

const AUTO_LOCK: Duration = Duration::from_secs(5 * 60);
const CLIPBOARD_CLEAR: Duration = Duration::from_secs(20);
const LOCKED: &str = "LOCKED";

struct Unlocked {
    key: vault::Key,
    last_active: Instant,
}

struct AppState {
    db: Mutex<Connection>,
    vault: Mutex<Option<Unlocked>>,
}

impl AppState {
    /// The vault key, or LOCKED. Using the vault counts as activity.
    fn key(&self) -> R<vault::Key> {
        let mut v = self.vault.lock().unwrap();
        match v.as_mut() {
            Some(u) if u.last_active.elapsed() < AUTO_LOCK => {
                u.last_active = Instant::now();
                Ok(u.key.clone())
            }
            _ => {
                *v = None;
                Err(LOCKED.into())
            }
        }
    }

    /// Drops the key (zeroized on drop). Returns true if it was unlocked.
    fn lock(&self) -> bool {
        self.vault.lock().unwrap().take().is_some()
    }

    fn unlock(&self, key: vault::Key) {
        *self.vault.lock().unwrap() = Some(Unlocked { key, last_active: Instant::now() });
    }
}

type S<'a> = State<'a, AppState>;

// ---------- categories ----------

#[tauri::command]
fn list_categories(s: S, kind: String) -> R<Vec<db::Category>> {
    db::list_categories(&s.db.lock().unwrap(), &kind)
}

#[tauri::command]
fn create_category(s: S, kind: String, name: String, parent_id: Option<i64>) -> R<i64> {
    db::create_category(&s.db.lock().unwrap(), &kind, &name, parent_id)
}

#[tauri::command]
fn rename_category(s: S, id: i64, name: String) -> R<()> {
    db::rename_category(&s.db.lock().unwrap(), id, &name)
}

#[tauri::command]
fn move_category(s: S, id: i64, parent_id: Option<i64>) -> R<()> {
    db::move_category(&s.db.lock().unwrap(), id, parent_id)
}

#[tauri::command]
fn delete_category(s: S, id: i64) -> R<()> {
    db::delete_category(&mut s.db.lock().unwrap(), id)
}

// ---------- notes ----------

#[tauri::command]
fn list_notes(s: S) -> R<Vec<db::NoteSummary>> {
    db::list_notes(&s.db.lock().unwrap())
}

#[tauri::command]
fn search_notes(s: S, q: String) -> R<Vec<db::NoteSummary>> {
    db::search_notes(&s.db.lock().unwrap(), &q)
}

#[tauri::command]
fn get_note(s: S, id: i64) -> R<db::Note> {
    db::get_note(&s.db.lock().unwrap(), id)
}

#[tauri::command]
fn create_note(s: S, category_id: Option<i64>) -> R<i64> {
    db::create_note(&s.db.lock().unwrap(), category_id)
}

#[tauri::command]
fn update_note(s: S, id: i64, title: String, body: String, plain: String) -> R<i64> {
    db::update_note(&s.db.lock().unwrap(), id, &title, &body, &plain)
}

#[tauri::command]
fn set_note_category(s: S, id: i64, category_id: Option<i64>) -> R<()> {
    db::set_note_category(&s.db.lock().unwrap(), id, category_id)
}

#[tauri::command]
fn set_note_pinned(s: S, id: i64, pinned: bool) -> R<()> {
    db::set_note_pinned(&s.db.lock().unwrap(), id, pinned)
}

/// Raw-bytes command: body is the image, headers carry note id and mime type.
#[tauri::command]
fn save_image(s: S, request: tauri::ipc::Request<'_>) -> R<i64> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("expected image bytes".into());
    };
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let note_id: i64 = header("x-note").and_then(|v| v.parse().ok()).ok_or("missing note id")?;
    let mime = header("x-mime").unwrap_or_default();
    // Only images: the img:// protocol serves this mime back, so never let it be text/html.
    if !matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp") {
        return Err("unsupported image type".into());
    }
    db::save_image(&s.db.lock().unwrap(), note_id, &mime, data)
}

// ---------- trash ----------

#[tauri::command]
fn list_trash(s: S) -> R<Vec<db::TrashItem>> {
    db::list_trash(&s.db.lock().unwrap())
}

#[tauri::command]
fn trash_item(s: S, kind: String, id: i64) -> R<()> {
    db::trash(&s.db.lock().unwrap(), &kind, id)
}

#[tauri::command]
fn restore_item(s: S, kind: String, id: i64) -> R<()> {
    db::restore(&s.db.lock().unwrap(), &kind, id)
}

#[tauri::command]
fn purge_item(s: S, kind: String, id: i64) -> R<()> {
    db::purge(&s.db.lock().unwrap(), &kind, id)
}

#[tauri::command]
fn empty_trash(s: S) -> R<()> {
    db::empty_trash(&s.db.lock().unwrap())
}

// ---------- vault ----------

#[derive(serde::Serialize)]
struct VaultStatus {
    initialized: bool,
    unlocked: bool,
}

#[tauri::command]
fn vault_status(s: S) -> R<VaultStatus> {
    Ok(VaultStatus {
        initialized: db::vault_initialized(&s.db.lock().unwrap())?,
        unlocked: s.key().is_ok(),
    })
}

fn check_strength(password: &str) -> R<()> {
    if password.chars().count() < 8 {
        return Err("Master password must be at least 8 characters".into());
    }
    Ok(())
}

// Async so the ~0.5 s Argon2 derivation runs off the UI thread.
#[tauri::command]
async fn vault_setup(s: S<'_>, password: String) -> R<()> {
    let password = Zeroizing::new(password);
    check_strength(&password)?;
    let kdf = vault::Kdf::fresh();
    let key = vault::derive(&password, &kdf)?;
    db::setup_vault(&s.db.lock().unwrap(), &kdf, &key)?;
    s.unlock(key);
    Ok(())
}

#[tauri::command]
async fn vault_unlock(s: S<'_>, password: String) -> R<()> {
    let password = Zeroizing::new(password);
    let kdf = db::load_kdf(&s.db.lock().unwrap())?;
    let key = vault::derive(&password, &kdf)?;
    db::check_key(&s.db.lock().unwrap(), &key)?;
    s.unlock(key);
    Ok(())
}

#[tauri::command]
async fn vault_change_password(s: S<'_>, old: String, new: String) -> R<()> {
    let (old, new) = (Zeroizing::new(old), Zeroizing::new(new));
    check_strength(&new)?;
    let old_key = vault::derive(&old, &db::load_kdf(&s.db.lock().unwrap())?)?;
    let kdf = vault::Kdf::fresh();
    let new_key = vault::derive(&new, &kdf)?;
    db::rekey(&mut s.db.lock().unwrap(), &old_key, &kdf, &new_key)?;
    s.unlock(new_key);
    Ok(())
}

#[tauri::command]
fn vault_lock(s: S) {
    s.lock();
}

/// Called by the UI (throttled) while the user is active, so reading doesn't trigger auto-lock.
#[tauri::command]
fn vault_touch(s: S) -> R<()> {
    s.key().map(|_| ())
}

#[tauri::command]
fn list_creds(s: S) -> R<Vec<db::CredSummary>> {
    let key = s.key()?;
    db::list_creds(&s.db.lock().unwrap(), &key)
}

#[tauri::command]
fn get_cred(s: S, id: i64) -> R<CredInput> {
    let key = s.key()?;
    db::get_cred(&s.db.lock().unwrap(), &key, id)
}

#[tauri::command]
fn save_cred(s: S, id: Option<i64>, cred: CredInput) -> R<i64> {
    let key = s.key()?;
    if cred.name.trim().is_empty() {
        return Err("Name is required".into());
    }
    db::save_cred(&s.db.lock().unwrap(), &key, id, &cred)
}

#[tauri::command]
fn set_cred_category(s: S, id: i64, category_id: Option<i64>) -> R<()> {
    db::set_cred_category(&s.db.lock().unwrap(), id, category_id)
}

/// Copies a secret without sending it to the UI, then clears the clipboard
/// after CLIPBOARD_CLEAR if it still holds that secret.
#[tauri::command]
fn copy_cred_field(s: S, id: i64, field: String) -> R<()> {
    let key = s.key()?;
    let value = Zeroizing::new(db::get_cred_field(&s.db.lock().unwrap(), &key, id, &field)?);
    let mut cb = arboard::Clipboard::new().map_err(err)?;
    set_clipboard_private(&mut cb, &value)?;
    std::thread::spawn(move || {
        std::thread::sleep(CLIPBOARD_CLEAR);
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if cb.get_text().is_ok_and(|t| t == *value) {
                let _ = cb.clear();
            }
        }
    });
    Ok(())
}

#[cfg(windows)]
fn set_clipboard_private(cb: &mut arboard::Clipboard, text: &str) -> R<()> {
    // Keep secrets out of Win+V history and cloud clipboard sync.
    use arboard::SetExtWindows;
    cb.set().exclude_from_history().exclude_from_cloud().text(text).map_err(err)
}

#[cfg(not(windows))]
fn set_clipboard_private(cb: &mut arboard::Clipboard, text: &str) -> R<()> {
    cb.set_text(text).map_err(err)
}

/// Serves note images at img://localhost/<id> (http://img.localhost/<id> on Windows).
fn image_response(app: &tauri::AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    let found = path
        .trim_start_matches('/')
        .parse::<i64>()
        .ok()
        .and_then(|id| db::get_image(&app.state::<AppState>().db.lock().unwrap(), id).ok());
    let builder = tauri::http::Response::builder();
    match found {
        Some((mime, data)) => builder
            .header("Content-Type", mime)
            .header("Cache-Control", "max-age=31536000, immutable")
            .body(data),
        None => builder.status(404).body(Vec::new()),
    }
    .unwrap()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .register_uri_scheme_protocol("img", |ctx, req| image_response(ctx.app_handle(), req.uri().path()))
        .setup(|app| {
            // ROTION_DATA_DIR lets tests run against a throwaway database.
            let dir = match std::env::var_os("ROTION_DATA_DIR") {
                Some(d) => d.into(),
                None => app.path().data_dir()?.join("Rotion"),
            };
            std::fs::create_dir_all(&dir)?;
            let conn = db::open(&dir.join("rotion.db"))?;
            app.manage(AppState { db: Mutex::new(conn), vault: Mutex::new(None) });

            // Auto-lock watcher: tells the UI when the idle timeout expires.
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(5));
                let s = handle.state::<AppState>();
                let expired = matches!(s.vault.lock().unwrap().as_ref(), Some(u) if u.last_active.elapsed() >= AUTO_LOCK);
                if expired && s.lock() {
                    let _ = handle.emit("vault-locked", ());
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Resized(_) = event {
                if window.is_minimized().unwrap_or(false) && window.state::<AppState>().lock() {
                    let _ = window.emit("vault-locked", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_categories,
            create_category,
            rename_category,
            move_category,
            delete_category,
            list_notes,
            search_notes,
            get_note,
            create_note,
            update_note,
            set_note_category,
            set_note_pinned,
            save_image,
            list_trash,
            trash_item,
            restore_item,
            purge_item,
            empty_trash,
            vault_status,
            vault_setup,
            vault_unlock,
            vault_change_password,
            vault_lock,
            vault_touch,
            list_creds,
            get_cred,
            save_cred,
            set_cred_category,
            copy_cred_field,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Rotion");
}
