# Rotion

A personal Notion-style desktop app: notes plus an encrypted credential vault. Tauri 2 (Rust) + Svelte 5 + SQLite.

## Features

**Notes**
- WYSIWYG editor (TipTap). Type `/` for the block menu: headings, lists, to-dos, quote, code, divider, image, link to note. Markdown shortcuts (`# `, `- `, `[ ] `, `> `, ```` ``` ````) also work.
- Images: paste, drop or `/image`. They are stored inside the database.
- Links between notes: type `[[` and pick a note. Click the link to jump to it.
- Nested folders. Drag notes or folders onto a folder in the sidebar, or use the folder dropdown above a note. Double-click a folder to rename it.
- Pin notes, full-text search (`Ctrl+K`), autosave.

**Vault**
- Master password: Argon2id key derivation and XChaCha20-Poly1305 for each username, password and note field. The name and URL/IP stay plaintext so the list can be searched.
- Copy a username or password without it passing through the UI. The clipboard clears after 20 s, and the copy is kept out of Windows clipboard history (Win+V) and cloud clipboard.
- Password generator, open the URL/IP in your browser, nested folders.
- Auto-locks after 5 minutes idle or when the window is minimized. `Ctrl+L` locks now.
- Change the master password: every credential is re-encrypted in one transaction.
- **The master password can't be recovered.** If you forget it, the credentials are gone.

**Trash**: deleted notes and credentials can be restored or deleted forever.

Shortcuts: `Ctrl+N` new, `Ctrl+K` search, `Ctrl+L` lock vault, `Ctrl+S` save credential.

## Data

Everything lives in one SQLite file: `%APPDATA%\Rotion\rotion.db`. Set `ROTION_DATA_DIR` to use a different folder, for example a throwaway one for testing.

## Develop

```sh
npm install
npm run tauri dev               # run the app
cd src-tauri && cargo test      # backend tests (crypto, DB, vault)
npm run check                   # Svelte/TypeScript type check
npm run tauri build             # installer -> src-tauri/target/release/bundle/nsis/
```

## Layout

```
src-tauri/src/vault.rs   key derivation, encrypt/decrypt
src-tauri/src/db.rs      schema, migrations, queries (+ tests)
src-tauri/src/lib.rs     Tauri commands, vault lock state, image protocol, clipboard
src/routes/+page.svelte  app shell, sidebar, shortcuts
src/lib/Notes.svelte     note list + editor pane
src/lib/Editor.svelte    TipTap setup, image paste/drop, link clicks
src/lib/suggest.ts       "/" menu and "[[" note picker
src/lib/Vault.svelte     lock screen, credential list and form
src/lib/Tree.svelte      folder tree with drag and drop
src/lib/Trash.svelte     trash view
src/lib/api.svelte.ts    types, invoke wrapper, toast, helpers
```

Schema changes: append a new entry to `MIGRATIONS` in `db.rs`. Never edit one that has already shipped.
