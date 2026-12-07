<script lang="ts">
  import "$lib/app.css";
  import { onMount } from "svelte";
  import { call, ui, type Category } from "$lib/api.svelte";
  import Tree from "$lib/Tree.svelte";
  import Notes from "$lib/Notes.svelte";
  import Vault from "$lib/Vault.svelte";
  import Trash from "$lib/Trash.svelte";

  type Section = "notes" | "vault" | "trash";
  let section = $state<Section>("notes");
  let noteCats = $state<Category[]>([]);
  let credCats = $state<Category[]>([]);
  let noteSel = $state<number | null>(null);
  let credSel = $state<number | null>(null);
  let notes = $state<Notes>();
  let vault = $state<Vault>();

  async function loadCats() {
    [noteCats, credCats] = await Promise.all([
      call<Category[]>("list_categories", { kind: "note" }),
      call<Category[]>("list_categories", { kind: "cred" }),
    ]);
  }

  onMount(loadCats);

  function keydown(e: KeyboardEvent) {
    if (!e.ctrlKey || e.altKey) return;
    const k = e.key.toLowerCase();
    if (k === "n") {
      e.preventDefault();
      if (section === "vault") vault?.newCred();
      else {
        section = "notes";
        notes?.newNote();
      }
    } else if (k === "k") {
      e.preventDefault();
      if (section === "vault") vault?.focusSearch();
      else {
        section = "notes";
        notes?.focusSearch();
      }
    } else if (k === "l") {
      e.preventDefault();
      vault?.lock();
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="app">
  <aside class="side">
    <div class="brand">Rotion</div>
    <nav>
      <button class:active={section === "notes"} onclick={() => (section = "notes")}>📝 Notes</button>
      <button class:active={section === "vault"} onclick={() => (section = "vault")}>🔐 Vault</button>
      <button class:active={section === "trash"} onclick={() => (section = "trash")}>🗑 Trash</button>
    </nav>
    {#if section === "notes"}
      <Tree kind="note" cats={noteCats} selected={noteSel} onselect={(id) => (noteSel = id)} onchange={loadCats} onmoved={() => notes?.reload()} />
    {:else if section === "vault"}
      <Tree kind="cred" cats={credCats} selected={credSel} onselect={(id) => (credSel = id)} onchange={loadCats} onmoved={() => vault?.reload()} />
    {:else}
      <div class="grow"></div>
    {/if}
    <div class="hint muted small">Ctrl+N new · Ctrl+K search · Ctrl+L lock</div>
  </aside>

  <!-- All sections stay mounted so switching keeps your place (open note, unsaved form). -->
  <main class:hide={section !== "notes"}>
    <Notes bind:this={notes} cats={noteCats} selectedCat={noteSel} active={section === "notes"} />
  </main>
  <main class:hide={section !== "vault"}>
    <Vault bind:this={vault} cats={credCats} selectedCat={credSel} active={section === "vault"} />
  </main>
  <main class:hide={section !== "trash"}>
    <Trash active={section === "trash"} />
  </main>

  {#if ui.toast}<div class="toast" role="status">{ui.toast}</div>{/if}
</div>

<style>
  .app { display: flex; height: 100vh; }
  .side {
    width: 250px;
    flex-shrink: 0;
    background: var(--bg-side);
    border-right: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .brand { font-weight: 700; font-size: 16px; padding: 16px 16px 8px; letter-spacing: 0.2px; }
  nav { display: flex; flex-direction: column; padding: 0 8px 8px; border-bottom: 1px solid var(--border); }
  nav button { text-align: left; padding: 6px 8px; }
  nav button.active { background: var(--bg-active); font-weight: 500; }
  .hint { padding: 10px 16px; border-top: 1px solid var(--border); }
  main { flex: 1; display: flex; min-width: 0; min-height: 0; }
  .hide { display: none; }
  .toast {
    position: fixed;
    bottom: 20px;
    left: 50%;
    transform: translateX(-50%);
    background: var(--text);
    color: var(--bg);
    padding: 8px 16px;
    border-radius: 8px;
    box-shadow: 0 4px 16px rgb(0 0 0 / 0.2);
    z-index: 100;
  }
</style>
