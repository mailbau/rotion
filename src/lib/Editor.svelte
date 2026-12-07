<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { Editor } from "@tiptap/core";
  import StarterKit from "@tiptap/starter-kit";
  import Image from "@tiptap/extension-image";
  import { TaskItem, TaskList } from "@tiptap/extension-list";
  import { Placeholder } from "@tiptap/extensions";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { call, toast, type NoteSummary } from "./api.svelte";
  import { NoteLinks, SlashCommands } from "./suggest";

  let {
    noteId,
    content,
    getNotes,
    onchange,
    onopen,
  }: {
    noteId: number;
    content: string;
    getNotes: () => NoteSummary[];
    onchange: (html: string, text: string) => void;
    onopen: (id: number) => void;
  } = $props();

  let el: HTMLDivElement;
  let fileInput: HTMLInputElement;
  let editor: Editor | undefined;

  const isImage = (f: File) => f.type.startsWith("image/");

  async function insertImages(files: File[], pos?: number) {
    for (const f of files.filter(isImage)) {
      const id = await call<number>("save_image", new Uint8Array(await f.arrayBuffer()), {
        headers: { "x-note": String(noteId), "x-mime": f.type },
      });
      const node = { type: "image", attrs: { src: convertFileSrc(String(id), "img") } };
      if (pos === undefined) editor?.chain().focus().insertContent(node).run();
      else editor?.chain().focus().insertContentAt(pos, node).run();
    }
  }

  export function focus() {
    // view.focus() is synchronous; commands.focus() waits a frame and would drop fast keystrokes.
    editor?.view.focus();
    editor?.commands.setTextSelection(1);
  }

  onMount(() => {
    editor = new Editor({
      element: el,
      content,
      extensions: [
        StarterKit.configure({ link: { openOnClick: false, autolink: true, defaultProtocol: "https" } }),
        Image,
        TaskList,
        TaskItem.configure({ nested: true }),
        Placeholder.configure({ placeholder: "Type '/' for commands, '[[' to link a note…" }),
        SlashCommands.configure({ pickImage: () => fileInput.click() }),
        NoteLinks.configure({ getNotes, currentId: noteId }),
      ],
      editorProps: {
        handlePaste: (_view, event) => {
          const files = [...(event.clipboardData?.files ?? [])];
          if (!files.some(isImage)) return false;
          insertImages(files);
          return true;
        },
        handleDrop: (view, event, _slice, moved) => {
          const files = [...(event.dataTransfer?.files ?? [])];
          if (moved || !files.some(isImage)) return false;
          insertImages(files, view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos);
          return true;
        },
        handleClick: (_view, _pos, event) => {
          const href = (event.target as HTMLElement).closest("a")?.getAttribute("href");
          if (!href) return false;
          const m = href.match(/^#note-(\d+)$/);
          if (m) onopen(Number(m[1]));
          else openUrl(href).catch((e) => toast(String(e)));
          return true;
        },
      },
      onUpdate: ({ editor }) => onchange(editor.getHTML(), editor.getText()),
    });
  });

  onDestroy(() => editor?.destroy());
</script>

<div class="editor" bind:this={el}></div>
<input
  type="file"
  accept="image/png,image/jpeg,image/gif,image/webp"
  multiple
  hidden
  bind:this={fileInput}
  onchange={() => {
    insertImages([...(fileInput.files ?? [])]);
    fileInput.value = "";
  }}
/>

<style>
  .editor { flex: 1; padding-bottom: 30vh; }
  .editor :global(.ProseMirror) { outline: none; line-height: 1.6; font-size: 15px; }
  .editor :global(.ProseMirror > * + *) { margin-top: 0.5em; }
  .editor :global(p) { margin: 0; }
  .editor :global(h1) { font-size: 1.8em; margin: 1em 0 0.2em; }
  .editor :global(h2) { font-size: 1.45em; margin: 0.9em 0 0.2em; }
  .editor :global(h3) { font-size: 1.2em; margin: 0.8em 0 0.2em; }
  .editor :global(ul), .editor :global(ol) { padding-left: 1.5em; margin: 0; }
  .editor :global(blockquote) { border-left: 3px solid var(--text); margin: 0; padding-left: 14px; }
  .editor :global(code) { background: var(--bg-hover); border-radius: 4px; padding: 0.1em 0.3em; font-size: 0.9em; color: var(--danger); }
  .editor :global(pre) { background: var(--bg-side); border-radius: var(--radius); padding: 12px 14px; overflow-x: auto; }
  .editor :global(pre code) { background: none; color: inherit; padding: 0; }
  .editor :global(hr) { border: none; border-top: 1px solid var(--border); margin: 1em 0; }
  .editor :global(img) { max-width: 100%; border-radius: var(--radius); display: block; }
  .editor :global(img.ProseMirror-selectednode) { outline: 2px solid var(--accent); }
  .editor :global(a) { color: inherit; text-decoration: underline; text-decoration-color: var(--muted); cursor: pointer; }
  .editor :global(a[href^="#note-"]) { text-decoration-style: dotted; font-weight: 500; }
  .editor :global(a[href^="#note-"])::before { content: "↗ "; color: var(--muted); font-weight: 400; }
  .editor :global(ul[data-type="taskList"]) { list-style: none; padding-left: 0.2em; }
  .editor :global(ul[data-type="taskList"] li) { display: flex; gap: 8px; align-items: flex-start; }
  .editor :global(ul[data-type="taskList"] li > label) { margin-top: 0.25em; }
  .editor :global(ul[data-type="taskList"] li > div) { flex: 1; }
  .editor :global(ul[data-type="taskList"] li[data-checked="true"] > div) { color: var(--muted); text-decoration: line-through; }
  .editor :global(.is-editor-empty:first-child::before) {
    content: attr(data-placeholder);
    color: var(--muted);
    float: left;
    height: 0;
    pointer-events: none;
  }
  /* popups are appended to <body>, outside this component */
  :global(.suggest) {
    position: fixed;
    z-index: 50;
    min-width: 220px;
    max-height: 300px;
    overflow-y: auto;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 8px;
    box-shadow: 0 6px 24px rgb(0 0 0 / 0.15);
    padding: 4px;
  }
  :global(.suggest button) { display: flex; justify-content: space-between; gap: 16px; width: 100%; text-align: left; }
  :global(.suggest button.active) { background: var(--bg-active); }
  :global(.suggest small) { color: var(--muted); }
  :global(.suggest .none) { padding: 6px 8px; color: var(--muted); }
</style>
