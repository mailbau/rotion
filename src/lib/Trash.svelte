<script lang="ts">
  import { untrack } from "svelte";
  import { ask } from "@tauri-apps/plugin-dialog";
  import { call, when, type TrashItem } from "./api.svelte";

  let { active }: { active: boolean } = $props();
  let items = $state<TrashItem[]>([]);

  async function load() {
    items = await call<TrashItem[]>("list_trash");
  }

  $effect(() => {
    if (active) untrack(load);
  });

  async function restore(t: TrashItem) {
    await call("restore_item", { kind: t.kind, id: t.id });
    await load();
  }

  async function purge(t: TrashItem) {
    const ok = await ask(`Permanently delete "${t.title || "Untitled"}"? This can't be undone.`, {
      title: "Delete forever",
      kind: "warning",
    });
    if (!ok) return;
    await call("purge_item", { kind: t.kind, id: t.id });
    await load();
  }

  async function emptyAll() {
    const ok = await ask(`Permanently delete all ${items.length} items in the trash? This can't be undone.`, {
      title: "Empty trash",
      kind: "warning",
    });
    if (!ok) return;
    await call("empty_trash");
    await load();
  }
</script>

<div class="pane">
  <div class="toolbar">
    <strong class="grow">Trash</strong>
    <button class="danger" disabled={!items.length} onclick={emptyAll}>Empty trash</button>
  </div>
  <div class="wrap">
    {#each items as t (t.kind + t.id)}
      <div class="item row">
        <span title={t.kind === "note" ? "Note" : "Credential"}>{t.kind === "note" ? "📄" : "🔑"}</span>
        <span class="grow ellipsis">{t.title || "Untitled"}</span>
        <span class="muted small">deleted {when(t.deletedAt)}</span>
        <button onclick={() => restore(t)}>Restore</button>
        <button class="danger" onclick={() => purge(t)}>Delete forever</button>
      </div>
    {:else}
      <div class="empty">Trash is empty.</div>
    {/each}
  </div>
</div>

<style>
  .wrap { max-width: 760px; width: 100%; margin: 0 auto; padding: 16px; }
  .item { padding: 8px 10px; border-radius: var(--radius); gap: 10px; }
  .item:hover { background: var(--bg-hover); }
</style>
