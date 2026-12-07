<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { ask } from "@tauri-apps/plugin-dialog";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import {
    call,
    descendants,
    DRAG_MIME,
    folderOptions,
    genPassword,
    toast,
    type Category,
    type Cred,
    type CredSummary,
  } from "./api.svelte";

  let { cats, selectedCat, active }: { cats: Category[]; selectedCat: number | null; active: boolean } = $props();

  type Status = "loading" | "setup" | "locked" | "open";
  let status = $state<Status>("loading");
  let pw = $state("");
  let pw2 = $state("");
  let busy = $state(false);

  let creds = $state<CredSummary[]>([]);
  let q = $state("");
  let selectedId = $state<number | null>(null);
  let form = $state<Cred | null>(null);
  let saved = $state("");
  let reveal = $state(false);
  let showGen = $state(false);
  let gen = $state({ length: 20, lower: true, upper: true, digits: true, symbols: true });
  let changingPw = $state(false);
  let oldPw = $state("");
  let searchInput = $state<HTMLInputElement>();
  let nameInput = $state<HTMLInputElement>();

  const dirty = $derived(form !== null && JSON.stringify(form) !== saved);
  const inFolder = $derived(selectedCat === null ? null : descendants(cats, selectedCat));
  const visible = $derived(
    creds.filter((c) => {
      if (inFolder !== null && (c.categoryId === null || !inFolder.has(c.categoryId))) return false;
      const s = q.trim().toLowerCase();
      return !s || [c.name, c.target, c.username].some((f) => f.toLowerCase().includes(s));
    }),
  );
  const genPreview = $derived(genPassword(gen.length, gen));

  async function refreshStatus() {
    const s = await call<{ initialized: boolean; unlocked: boolean }>("vault_status");
    status = !s.initialized ? "setup" : s.unlocked ? "open" : "locked";
    if (status === "open") await reload();
  }

  export async function reload() {
    if (status === "open") creds = await call<CredSummary[]>("list_creds");
  }

  $effect(() => {
    if (active) untrack(refreshStatus);
  });

  /** Forget everything decrypted and show the lock screen. */
  function onLocked() {
    if (status === "setup" || status === "loading") return;
    status = "locked";
    creds = [];
    form = null;
    saved = "";
    selectedId = null;
    reveal = false;
    changingPw = false;
  }

  export async function lock() {
    if (status !== "open") return;
    await call("vault_lock");
    onLocked();
  }

  // Activity anywhere in the app keeps the vault open; idle for 5 minutes locks it (enforced in Rust).
  let lastTouch = 0;
  function activity() {
    if (status !== "open" || Date.now() - lastTouch < 30_000) return;
    lastTouch = Date.now();
    invoke("vault_touch").catch(onLocked);
  }

  onMount(() => {
    const un = listen("vault-locked", onLocked);
    window.addEventListener("vault-locked", onLocked);
    const evs = ["mousemove", "mousedown", "keydown", "wheel"] as const;
    evs.forEach((e) => window.addEventListener(e, activity, { passive: true }));
    return () => {
      un.then((f) => f());
      window.removeEventListener("vault-locked", onLocked);
      evs.forEach((e) => window.removeEventListener(e, activity));
    };
  });

  async function setup(e: SubmitEvent) {
    e.preventDefault();
    if (pw.length < 8) return toast("Use at least 8 characters");
    if (pw !== pw2) return toast("Passwords don't match");
    busy = true;
    try {
      await call("vault_setup", { password: pw });
      pw = pw2 = "";
      status = "open";
      await reload();
    } finally {
      busy = false;
    }
  }

  async function unlock(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    try {
      await call("vault_unlock", { password: pw });
      status = "open";
      await reload();
    } catch {
      // toast already shown
    } finally {
      pw = "";
      busy = false;
    }
  }

  async function changePassword(e: SubmitEvent) {
    e.preventDefault();
    if (pw.length < 8) return toast("Use at least 8 characters");
    if (pw !== pw2) return toast("New passwords don't match");
    busy = true;
    try {
      await call("vault_change_password", { old: oldPw, new: pw });
      toast("Master password changed");
      changingPw = false;
      oldPw = pw = pw2 = "";
    } finally {
      busy = false;
    }
  }

  async function confirmDiscard() {
    return !dirty || (await ask("Discard unsaved changes to this credential?", { title: "Unsaved changes", kind: "warning" }));
  }

  async function select(id: number) {
    if (id === selectedId || !(await confirmDiscard())) return;
    const c = await call<Cred>("get_cred", { id });
    selectedId = id;
    form = c;
    saved = JSON.stringify(c);
    reveal = false;
    showGen = false;
    changingPw = false;
  }

  export async function newCred() {
    if (status !== "open" || !(await confirmDiscard())) return;
    selectedId = null;
    form = { name: "", target: "", username: "", password: "", notes: "", categoryId: selectedCat };
    saved = JSON.stringify(form);
    reveal = true;
    changingPw = false;
    await tick();
    nameInput?.focus();
  }

  export function focusSearch() {
    searchInput?.focus();
    searchInput?.select();
  }

  async function save() {
    if (!form || !dirty) return;
    if (!form.name.trim()) return toast("Give it a name");
    selectedId = await call<number>("save_cred", { id: selectedId, cred: form });
    saved = JSON.stringify(form);
    toast("Saved");
    await reload();
  }

  async function trashCurrent() {
    if (selectedId === null) {
      form = null;
      return;
    }
    await call("trash_item", { kind: "cred", id: selectedId });
    form = null;
    selectedId = null;
    toast("Moved to trash");
    await reload();
  }

  async function copy(field: "username" | "password") {
    if (selectedId === null) return;
    await call("copy_cred_field", { id: selectedId, field });
    toast(`${field === "password" ? "Password" : "Username"} copied, clipboard clears in 20 s`);
  }

  function open(target: string) {
    const url = /^[a-z][a-z0-9+.-]*:\/\//i.test(target) ? target : `http://${target}`;
    openUrl(url).catch((e) => toast(String(e)));
  }

  function dragStart(e: DragEvent, id: number) {
    e.dataTransfer!.setData(DRAG_MIME, JSON.stringify({ type: "cred", id }));
    e.dataTransfer!.effectAllowed = "move";
  }

  function formKey(e: KeyboardEvent) {
    if (e.ctrlKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      save();
    }
  }
</script>

{#if status === "setup" || status === "locked"}
  <div class="gate">
    <form class="card" onsubmit={status === "setup" ? setup : unlock}>
      <div class="lock-icon">🔒</div>
      {#if status === "setup"}
        <h2>Create your vault</h2>
        <p class="muted">
          Pick a master password. It encrypts every username, password and note in the vault.
          <strong>It can't be recovered.</strong> If you forget it, the saved credentials are lost.
        </p>
        <input type="password" placeholder="Master password (8+ characters)" bind:value={pw} autocomplete="new-password" />
        <input type="password" placeholder="Repeat master password" bind:value={pw2} autocomplete="new-password" />
        <button class="primary" disabled={busy}>{busy ? "Creating…" : "Create vault"}</button>
      {:else}
        <h2>Vault locked</h2>
        <!-- svelte-ignore a11y_autofocus -->
        <input type="password" placeholder="Master password" bind:value={pw} autofocus autocomplete="current-password" />
        <button class="primary" disabled={busy || !pw}>{busy ? "Unlocking…" : "Unlock"}</button>
      {/if}
    </form>
  </div>
{:else if status === "open"}
  <div class="list-col">
    <div class="list-head">
      <input bind:this={searchInput} bind:value={q} placeholder="Search vault  (Ctrl+K)" />
      <button class="primary" title="New credential (Ctrl+N)" onclick={newCred}>New</button>
    </div>
    <div class="list">
      {#each visible as c (c.id)}
        <button
          class="list-item"
          class:active={selectedId === c.id}
          draggable="true"
          ondragstart={(e) => dragStart(e, c.id)}
          onclick={() => select(c.id)}
        >
          <div class="title ellipsis">{c.name}</div>
          <div class="sub ellipsis">{c.username || "—"}{c.target ? ` · ${c.target}` : ""}</div>
        </button>
      {:else}
        <div class="empty">{q ? "No matches" : "No credentials here yet."}</div>
      {/each}
    </div>
    <div class="foot row">
      <button onclick={lock} title="Lock vault (Ctrl+L)">🔒 Lock</button>
      <span class="grow"></span>
      <button class="muted" onclick={() => { changingPw = true; form = null; selectedId = null; }}>Change master password</button>
    </div>
  </div>

  <div class="pane">
    {#if changingPw}
      <form class="detail" onsubmit={changePassword}>
        <h2>Change master password</h2>
        <p class="muted">Every credential is re-encrypted with the new password.</p>
        <label>Current password<input type="password" bind:value={oldPw} autocomplete="current-password" /></label>
        <label>New password<input type="password" bind:value={pw} autocomplete="new-password" /></label>
        <label>Repeat new password<input type="password" bind:value={pw2} autocomplete="new-password" /></label>
        <div class="row">
          <button class="primary" disabled={busy || !oldPw || !pw}>{busy ? "Re-encrypting…" : "Change password"}</button>
          <button type="button" onclick={() => { changingPw = false; oldPw = pw = pw2 = ""; }}>Cancel</button>
        </div>
      </form>
    {:else if form}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="detail" onkeydown={formKey}>
        <input class="name-input" bind:this={nameInput} bind:value={form.name} placeholder="Name, e.g. Home router" />

        <label>URL or IP
          <div class="row">
            <input class="grow" bind:value={form.target} placeholder="https://example.com or 192.168.1.1" />
            <button disabled={!form.target.trim()} onclick={() => open(form!.target)}>Open</button>
          </div>
        </label>

        <label>Username
          <div class="row">
            <input class="grow" bind:value={form.username} autocomplete="off" spellcheck="false" />
            <button disabled={selectedId === null || dirty} title={dirty ? "Save first" : "Copy"} onclick={() => copy("username")}>Copy</button>
          </div>
        </label>

        <label>Password
          <div class="row">
            <input class="grow mono" type={reveal ? "text" : "password"} bind:value={form.password} autocomplete="off" spellcheck="false" />
            <button onclick={() => (reveal = !reveal)}>{reveal ? "Hide" : "Show"}</button>
            <button disabled={selectedId === null || dirty} title={dirty ? "Save first" : "Copy"} onclick={() => copy("password")}>Copy</button>
            <button onclick={() => (showGen = !showGen)}>Generate</button>
          </div>
        </label>

        {#if showGen}
          <div class="gen">
            <div class="mono preview">{genPreview}</div>
            <div class="row wrap">
              <label class="inline">Length {gen.length}<input type="range" min="8" max="64" bind:value={gen.length} /></label>
              <label class="inline"><input type="checkbox" bind:checked={gen.lower} /> a-z</label>
              <label class="inline"><input type="checkbox" bind:checked={gen.upper} /> A-Z</label>
              <label class="inline"><input type="checkbox" bind:checked={gen.digits} /> 0-9</label>
              <label class="inline"><input type="checkbox" bind:checked={gen.symbols} /> !@#</label>
            </div>
            <div class="row">
              <button class="primary" disabled={!genPreview} onclick={() => { form!.password = genPreview; reveal = true; showGen = false; }}>Use this password</button>
              <button onclick={() => (gen = { ...gen })}>Regenerate</button>
            </div>
          </div>
        {/if}

        <label>Folder
          <select value={form.categoryId ?? ""} onchange={(e) => (form!.categoryId = e.currentTarget.value ? Number(e.currentTarget.value) : null)}>
            <option value="">No folder</option>
            {#each folderOptions(cats) as f (f.id)}<option value={f.id}>{f.label}</option>{/each}
          </select>
        </label>

        <label>Notes<textarea rows="5" bind:value={form.notes} placeholder="Security questions, PINs, anything else (encrypted)"></textarea></label>

        <div class="row">
          <button class="primary" disabled={!dirty} onclick={save} title="Ctrl+S">{selectedId === null ? "Create" : "Save"}</button>
          {#if dirty}<span class="muted small">Unsaved changes</span>{/if}
          <span class="grow"></span>
          <button class="danger" onclick={trashCurrent}>{selectedId === null ? "Discard" : "Delete"}</button>
        </div>
      </div>
    {:else}
      <div class="empty center">
        <p>Select a credential or add a new one.</p>
        <button class="primary" onclick={newCred}>New credential</button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .gate { flex: 1; display: grid; place-items: center; }
  .card { width: 360px; display: flex; flex-direction: column; gap: 10px; text-align: center; }
  .card h2 { margin: 0; }
  .card p { margin: 0 0 6px; line-height: 1.5; }
  .lock-icon { font-size: 40px; }
  .foot { padding: 8px; border-top: 1px solid var(--border); }
  .detail { max-width: 620px; width: 100%; margin: 0 auto; padding: 32px 40px; display: flex; flex-direction: column; gap: 14px; }
  .detail h2 { margin: 0; }
  label { display: flex; flex-direction: column; gap: 4px; font-size: 12px; color: var(--muted); }
  label input, label textarea, label select { color: var(--text); font-size: 14px; }
  label.inline { flex-direction: row; align-items: center; gap: 6px; font-size: 13px; }
  .name-input { font-size: 1.8em; font-weight: 700; border: none; padding: 0; background: transparent; }
  .mono { font-family: ui-monospace, Consolas, monospace; }
  .gen { border: 1px solid var(--border); border-radius: 8px; padding: 12px; display: flex; flex-direction: column; gap: 10px; }
  .preview { word-break: break-all; font-size: 15px; }
  .wrap { flex-wrap: wrap; gap: 14px; }
  textarea { resize: vertical; }
  .center { margin: auto; }
</style>
