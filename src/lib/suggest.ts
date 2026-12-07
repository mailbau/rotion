// Editor popups: "/" command menu and "[[" note-link picker, both built on TipTap Suggestion.
import { Extension, type Editor, type Range } from "@tiptap/core";
import { PluginKey } from "@tiptap/pm/state";
import Suggestion, { exitSuggestion, type SuggestionProps } from "@tiptap/suggestion";
import type { NoteSummary } from "./api.svelte";

/** A small floating list positioned under the cursor, driven by the keyboard or mouse. */
function popup<T>(key: PluginKey, label: (item: T) => string, hint?: (item: T) => string) {
  return () => {
    let el: HTMLDivElement;
    let props: SuggestionProps<T, T>;
    let index = 0;

    const draw = () => {
      el.replaceChildren(
        ...(props.items.length
          ? props.items.map((item, i) => {
              const b = document.createElement("button");
              b.className = i === index ? "active" : "";
              b.append(label(item));
              const h = hint?.(item);
              if (h) b.append(Object.assign(document.createElement("small"), { textContent: h }));
              b.onmousedown = (e) => {
                e.preventDefault();
                props.command(item);
              };
              return b;
            })
          : [Object.assign(document.createElement("div"), { className: "none", textContent: "No results" })]),
      );
      const r = props.clientRect?.();
      if (r) {
        el.style.left = `${Math.min(r.left, innerWidth - el.offsetWidth - 8)}px`;
        const below = r.bottom + 4;
        el.style.top = `${below + el.offsetHeight > innerHeight ? r.top - el.offsetHeight - 4 : below}px`;
      }
      el.querySelector(".active")?.scrollIntoView({ block: "nearest" });
    };

    return {
      onStart(p: SuggestionProps<T, T>) {
        props = p;
        index = 0;
        el = document.createElement("div");
        el.className = "suggest";
        document.body.append(el);
        draw();
      },
      onUpdate(p: SuggestionProps<T, T>) {
        props = p;
        index = 0;
        draw();
      },
      onKeyDown({ event, view }: { event: KeyboardEvent; view: import("@tiptap/pm/view").EditorView }) {
        const n = props.items.length;
        if (event.key === "ArrowDown" && n) index = (index + 1) % n;
        else if (event.key === "ArrowUp" && n) index = (index - 1 + n) % n;
        else if (event.key === "Enter" || event.key === "Tab") {
          if (!n) return false;
          props.command(props.items[index]);
          return true;
        } else if (event.key === "Escape") {
          exitSuggestion(view, key);
          return true;
        } else return false;
        draw();
        return true;
      },
      onExit() {
        el?.remove();
      },
    };
  };
}

type Cmd = { title: string; hint: string; run: (e: Editor, r: Range) => void };

const slashKey = new PluginKey("slash");

export const SlashCommands = Extension.create<{ pickImage: () => void }>({
  name: "slashCommands",
  addOptions: () => ({ pickImage: () => {} }),
  addProseMirrorPlugins() {
    const pickImage = () => this.options.pickImage();
    const c = (e: Editor, r: Range) => e.chain().focus().deleteRange(r);
    const commands: Cmd[] = [
      { title: "Text", hint: "Plain paragraph", run: (e, r) => c(e, r).setParagraph().run() },
      { title: "Heading 1", hint: "#", run: (e, r) => c(e, r).setHeading({ level: 1 }).run() },
      { title: "Heading 2", hint: "##", run: (e, r) => c(e, r).setHeading({ level: 2 }).run() },
      { title: "Heading 3", hint: "###", run: (e, r) => c(e, r).setHeading({ level: 3 }).run() },
      { title: "Bulleted list", hint: "-", run: (e, r) => c(e, r).toggleBulletList().run() },
      { title: "Numbered list", hint: "1.", run: (e, r) => c(e, r).toggleOrderedList().run() },
      { title: "To-do list", hint: "[ ]", run: (e, r) => c(e, r).toggleTaskList().run() },
      { title: "Quote", hint: ">", run: (e, r) => c(e, r).setBlockquote().run() },
      { title: "Code block", hint: "```", run: (e, r) => c(e, r).setCodeBlock().run() },
      { title: "Divider", hint: "---", run: (e, r) => c(e, r).setHorizontalRule().run() },
      { title: "Image", hint: "Upload or paste", run: (e, r) => { c(e, r).run(); pickImage(); } },
      { title: "Link to note", hint: "[[", run: (e, r) => c(e, r).insertContent("[[").run() },
    ];
    return [
      Suggestion<Cmd, Cmd>({
        editor: this.editor,
        pluginKey: slashKey,
        char: "/",
        items: ({ query }) => commands.filter((x) => x.title.toLowerCase().includes(query.toLowerCase())),
        command: ({ editor, range, props }) => props.run(editor, range),
        render: popup<Cmd>(slashKey, (x) => x.title, (x) => x.hint),
      }),
    ];
  },
});

const linkKey = new PluginKey("noteLink");

export const NoteLinks = Extension.create<{ getNotes: () => NoteSummary[]; currentId: number }>({
  name: "noteLinks",
  addOptions: () => ({ getNotes: () => [], currentId: 0 }),
  addProseMirrorPlugins() {
    const { getNotes, currentId } = this.options;
    return [
      Suggestion<NoteSummary, NoteSummary>({
        editor: this.editor,
        pluginKey: linkKey,
        char: "[[",
        allowSpaces: true,
        items: ({ query }) =>
          getNotes()
            .filter((n) => n.id !== currentId && (n.title || "Untitled").toLowerCase().includes(query.toLowerCase()))
            .slice(0, 8),
        command: ({ editor, range, props: note }) =>
          editor
            .chain()
            .focus()
            .deleteRange(range)
            .insertContent([
              { type: "text", text: note.title || "Untitled", marks: [{ type: "link", attrs: { href: `#note-${note.id}` } }] },
              { type: "text", text: " " },
            ])
            .run(),
        render: popup<NoteSummary>(linkKey, (n) => n.title || "Untitled"),
      }),
    ];
  },
});
