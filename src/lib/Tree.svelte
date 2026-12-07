<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { call, DRAG_MIME, type Category, type Kind } from "./api.svelte";

  let {
    kind,
    cats,
    selected,
    onselect,
    onchange,
    onmoved,
  }: {
    kind: Kind;
    cats: Category[];
    selected: number | null;
    onselect: (id: number | null) => void;
    onchange: () => Promise<void>;
    onmoved: () => void;
  } = $props();

  let open = $state<Record<number, boolean>>({});
  let renaming = $state<number | null>(null);
  /** Parent of the folder being created: undefined = not creating, null = top level. */
  let creatingIn = $state<number | null | undefined>(undefined);
  let draft = $state("");
  let dropOn = $state<number | "root" | null>(null);

  const children = (parent: number | null) => cats.filter((c) => c.parentId === parent);
  const focus = (node: HTMLInputElement) => { node.focus(); node.select(); };

  function startCreate(parent: number | null) {
    creatingIn = parent;
    draft = "";
    if (parent !== null) open[parent] = true;
  }

  async function commitCreate() {
    const parent = creatingIn;
    creatingIn = undefined;
    if (parent === undefined || !draft.trim()) return;
    const id = await call<number>("create_category", { kind, name: draft, parentId: parent });
    await onchange();
    onselect(id);
  }

  async function commitRename() {
    const id = renaming;
    renaming = null;
    if (id === null || !draft.trim()) return;
    await call("rename_category", { id, name: draft });
    await onchange();
  }

  async function remove(c: Category) {
    const ok = await ask(`Delete folder "${c.name}"?\n\nNothing inside is deleted: its subfolders and items move up one level.`, {
      title: "Delete folder",
      kind: "warning",
    });
    if (!ok) return;
    await call("delete_category", { id: c.id });
    if (selected === c.id) onselect(c.parentId);
    await onchange();
    onmoved();
  }

  function dragStart(e: DragEvent, id: number) {
    e.dataTransfer!.setData(DRAG_MIME, JSON.stringify({ type: "folder", id }));
    e.dataTransfer!.effectAllowed = "move";
  }

  function dragOver(e: DragEvent, target: number | "root") {
    if (!e.dataTransfer?.types.includes(DRAG_MIME)) return;
    e.preventDefault();
    dropOn = target;
  }

  async function drop(e: DragEvent, parent: number | null) {
    e.preventDefault();
    e.stopPropagation();
    dropOn = null;
    const d = JSON.parse(e.dataTransfer!.getData(DRAG_MIME) || "null") as { type: string; id: number } | null;
    if (!d) return;
    if (d.type === "folder") {
      if (d.id === parent) return;
      await call("move_category", { id: d.id, parentId: parent });
      if (parent !== null) open[parent] = true;
      await onchange();
    } else {
      await call(d.type === "note" ? "set_note_category" : "set_cred_category", { id: d.id, categoryId: parent });
      onmoved();
    }
  }

  function keys(e: KeyboardEvent, commit: () => void, cancel: () => void) {
    if (e.key === "Enter") commit();
    if (e.key === "Escape") cancel();
  }
</script>

<div class="tree" role="tree">
  <div class="head row">
    <span class="grow muted small">FOLDERS</span>
    <button class="icon" title="New folder" onclick={() => startCreate(null)}>+</button>
  </div>

  <button
    class="node root"
    class:active={selected === null}
    class:drop={dropOn === "root"}
    onclick={() => onselect(null)}
    ondragover={(e) => dragOver(e, "root")}
    ondragleave={() => (dropOn = null)}
    ondrop={(e) => drop(e, null)}
  >
    {kind === "note" ? "All notes" : "All credentials"}
  </button>

  {@render level(null, 0)}
</div>

{#snippet newFolder(depth: number)}
  <div class="node row" style:padding-left="{22 + depth * 14}px">
    <input
      class="grow"
      placeholder="Folder name"
      bind:value={draft}
      use:focus
      onblur={commitCreate}
      onkeydown={(e) => keys(e, commitCreate, () => (creatingIn = undefined))}
    />
  </div>
{/snippet}

{#snippet level(parent: number | null, depth: number)}
  {#each children(parent) as c (c.id)}
    {@const hasKids = children(c.id).length > 0}
    <div
      class="node row folder"
      class:active={selected === c.id}
      class:drop={dropOn === c.id}
      style:padding-left="{4 + depth * 14}px"
      role="treeitem"
      tabindex="-1"
      aria-selected={selected === c.id}
      aria-expanded={hasKids ? !!open[c.id] : undefined}
      draggable={renaming !== c.id}
      ondragstart={(e) => dragStart(e, c.id)}
      ondragover={(e) => dragOver(e, c.id)}
      ondragleave={() => (dropOn = null)}
      ondrop={(e) => drop(e, c.id)}
    >
      <button
        class="icon chev"
        style:visibility={hasKids ? "visible" : "hidden"}
        aria-label={open[c.id] ? "Collapse" : "Expand"}
        onclick={() => (open[c.id] = !open[c.id])}>{open[c.id] ? "▾" : "▸"}</button
      >
      {#if renaming === c.id}
        <input
          class="grow"
          bind:value={draft}
          use:focus
          onblur={commitRename}
          onkeydown={(e) => keys(e, commitRename, () => (renaming = null))}
        />
      {:else}
        <button
          class="grow name ellipsis"
          title="Double-click to rename"
          onclick={() => onselect(c.id)}
          ondblclick={() => { renaming = c.id; draft = c.name; }}>{c.name}</button
        >
        <span class="actions">
          <button class="icon" title="New subfolder" onclick={() => startCreate(c.id)}>+</button>
          <button class="icon" title="Rename" onclick={() => { renaming = c.id; draft = c.name; }}>✎</button>
          <button class="icon" title="Delete folder" onclick={() => remove(c)}>×</button>
        </span>
      {/if}
    </div>
    {#if creatingIn === c.id}{@render newFolder(depth + 1)}{/if}
    {#if open[c.id]}{@render level(c.id, depth + 1)}{/if}
  {/each}
  {#if parent === null && creatingIn === null}{@render newFolder(0)}{/if}
{/snippet}

<style>
  .tree { padding: 8px; overflow-y: auto; flex: 1; }
  .head { padding: 4px 4px 4px 8px; }
  .node { border-radius: var(--radius); min-height: 30px; }
  .root { width: 100%; text-align: left; padding: 6px 8px; }
  .folder { gap: 0; }
  .folder:hover { background: var(--bg-hover); }
  .active, .active:hover { background: var(--bg-active); }
  .drop { outline: 2px solid var(--accent); outline-offset: -2px; }
  .name { text-align: left; padding: 6px 4px; }
  .name:hover { background: none; }
  .chev { width: 20px; padding: 0; font-size: 11px; }
  .actions { display: none; }
  .folder:hover .actions, .folder:focus-within .actions { display: flex; }
  input { padding: 3px 6px; }
</style>
