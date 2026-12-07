<script lang="ts">
  import { tick, untrack } from "svelte";
  import Editor from "./Editor.svelte";
  import {
    call,
    descendants,
    DRAG_MIME,
    folderOptions,
    highlight,
    toast,
    when,
    type Category,
    type Note,
    type NoteSummary,
  } from "./api.svelte";

  let { cats, selectedCat, active }: { cats: Category[]; selectedCat: number | null; active: boolean } = $props();

  let notes = $state<NoteSummary[]>([]);
  let results = $state<NoteSummary[] | null>(null);
  let q = $state("");
  let current = $state<Note | null>(null);
  let title = $state("");
  let status = $state("");
  let searchInput: HTMLInputElement;
  let titleInput = $state<HTMLInputElement>();

  // Edits not yet written to the DB. Saved 500 ms after typing stops, or before switching notes.
  let pending: { title: string; body: string; plain: string } | null = null;
  let saveTimer: ReturnType<typeof setTimeout>;
  let lastBody = "";
  let lastPlain = "";

  const inFolder = $derived(selectedCat === null ? null : descendants(cats, selectedCat));
  const visible = $derived(
    results ?? notes.filter((n) => inFolder === null || (n.categoryId !== null && inFolder.has(n.categoryId))),
  );
  const catName = (id: number | null) => cats.find((c) => c.id === id)?.name;

  export async function reload() {
    notes = await call<NoteSummary[]>("list_notes");
    if (q.trim()) await search();
  }

  $effect(() => {
    if (active) untrack(reload);
  });

  async function search() {
    results = q.trim() ? await call<NoteSummary[]>("search_notes", { q }) : null;
  }

  export function focusSearch() {
    searchInput.focus();
    searchInput.select();
  }

  async function flush() {
    clearTimeout(saveTimer);
    if (!current || !pending) return;
    const p = pending;
    pending = null;
    const id = current.id;
    status = "Saving…";
    const updatedAt = await call<number>("update_note", { id, ...p });
    status = "Saved";
    const n = notes.find((n) => n.id === id);
    if (n) Object.assign(n, { title: p.title, excerpt: p.plain.slice(0, 160), updatedAt });
  }

  function schedule() {
    pending = { title, body: lastBody, plain: lastPlain };
    status = "Editing…";
    clearTimeout(saveTimer);
    saveTimer = setTimeout(flush, 500);
  }

  export async function openNote(id: number) {
    await flush();
    const n = await call<Note>("get_note", { id });
    if (n.deletedAt !== null) {
      toast("That note is in the trash");
      return;
    }
    current = n;
    title = n.title;
    lastBody = n.body;
    lastPlain = n.plain;
    status = "";
  }

  export async function newNote() {
    await flush();
    const id = await call<number>("create_note", { categoryId: selectedCat });
    q = "";
    results = null;
    await reload();
    await openNote(id);
    await tick();
    titleInput?.focus();
  }

  async function togglePin() {
    if (!current) return;
    current.pinned = !current.pinned;
    await call("set_note_pinned", { id: current.id, pinned: current.pinned });
    await reload();
  }

  async function moveTo(categoryId: number | null) {
    if (!current) return;
    current.categoryId = categoryId;
    await call("set_note_category", { id: current.id, categoryId });
    await reload();
  }

  async function trashCurrent() {
    if (!current) return;
    await flush();
    await call("trash_item", { kind: "note", id: current.id });
    current = null;
    toast("Moved to trash");
    await reload();
  }

  function titleKey(e: KeyboardEvent) {
    if (e.key === "Enter" || e.key === "ArrowDown") {
      e.preventDefault();
      editorRef?.focus();
    }
  }

  let editorRef = $state<Editor>();

  function dragStart(e: DragEvent, id: number) {
    e.dataTransfer!.setData(DRAG_MIME, JSON.stringify({ type: "note", id }));
    e.dataTransfer!.effectAllowed = "move";
  }
</script>

<div class="list-col">
  <div class="list-head">
    <input bind:this={searchInput} bind:value={q} oninput={search} placeholder="Search notes  (Ctrl+K)" />
    <button class="primary" title="New note (Ctrl+N)" onclick={newNote}>New</button>
  </div>
  <div class="list">
    {#each visible as n (n.id)}
      <button
        class="list-item"
        class:active={current?.id === n.id}
        draggable="true"
        ondragstart={(e) => dragStart(e, n.id)}
        onclick={() => openNote(n.id)}
      >
        <div class="row">
          <span class="title grow ellipsis">{n.title || "Untitled"}</span>
          {#if n.pinned}<span class="muted small" title="Pinned">📌</span>{/if}
        </div>
        <div class="sub ellipsis">
          {#if results}{@html highlight(n.excerpt)}{:else}{n.excerpt || "Empty note"}{/if}
        </div>
        <div class="sub">
          {when(n.updatedAt)}{#if catName(n.categoryId) && (selectedCat === null || n.categoryId !== selectedCat)}{` · ${catName(n.categoryId)}`}{/if}
        </div>
      </button>
    {:else}
      <div class="empty">{q ? "No matches" : "No notes here yet.\nPress Ctrl+N to create one."}</div>
    {/each}
  </div>
</div>

<div class="pane">
  {#if current}
    <div class="toolbar">
      <select
        title="Folder"
        value={current.categoryId ?? ""}
        onchange={(e) => moveTo(e.currentTarget.value ? Number(e.currentTarget.value) : null)}
      >
        <option value="">No folder</option>
        {#each folderOptions(cats) as f (f.id)}<option value={f.id}>{f.label}</option>{/each}
      </select>
      <span class="grow"></span>
      <span class="muted small">{status}</span>
      <button onclick={togglePin} title={current.pinned ? "Unpin" : "Pin to top"}>{current.pinned ? "Unpin" : "Pin"}</button>
      <button class="danger" onclick={trashCurrent} title="Move to trash">Delete</button>
    </div>
    <div class="doc">
      <input
        class="title-input"
        bind:this={titleInput}
        bind:value={title}
        oninput={schedule}
        onkeydown={titleKey}
        placeholder="Untitled"
      />
      {#key current.id}
        <Editor
          bind:this={editorRef}
          noteId={current.id}
          content={current.body}
          getNotes={() => notes}
          onopen={openNote}
          onchange={(html, text) => {
            lastBody = html;
            lastPlain = text;
            schedule();
          }}
        />
      {/key}
    </div>
  {:else}
    <div class="empty grow-center">
      <p>Select a note or create a new one.</p>
      <button class="primary" onclick={newNote}>New note</button>
    </div>
  {/if}
</div>

<style>
  .doc { max-width: 780px; width: 100%; margin: 0 auto; padding: 40px 48px 0; display: flex; flex-direction: column; flex: 1; }
  .title-input {
    font-size: 2.2em;
    font-weight: 700;
    border: none;
    padding: 0;
    margin-bottom: 16px;
    background: transparent;
  }
  .grow-center { margin: auto; }
  .empty { white-space: pre-line; }
</style>
