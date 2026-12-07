import { invoke, type InvokeArgs, type InvokeOptions } from "@tauri-apps/api/core";

export type Kind = "note" | "cred";
export interface Category { id: number; name: string; parentId: number | null }
export interface NoteSummary { id: number; title: string; categoryId: number | null; pinned: boolean; updatedAt: number; excerpt: string }
export interface Note { id: number; title: string; body: string; plain: string; categoryId: number | null; pinned: boolean; createdAt: number; updatedAt: number; deletedAt: number | null }
export interface CredSummary { id: number; name: string; target: string; username: string; categoryId: number | null; updatedAt: number }
export interface Cred { name: string; target: string; username: string; password: string; notes: string; categoryId: number | null }
export interface TrashItem { kind: Kind; id: number; title: string; deletedAt: number }

/** Drag payload type used between lists and the folder tree. */
export const DRAG_MIME = "application/x-rotion";

export const ui = $state({ toast: "" });
let toastTimer: ReturnType<typeof setTimeout>;
export function toast(msg: string) {
  ui.toast = msg;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (ui.toast = ""), 3500);
}

/** invoke() that shows errors as a toast; a LOCKED error tells the vault to show its lock screen. */
export async function call<T = void>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  try {
    return await invoke<T>(cmd, args, options);
  } catch (e) {
    if (e === "LOCKED") window.dispatchEvent(new Event("vault-locked"));
    else toast(String(e));
    throw e;
  }
}

export function when(ms: number) {
  const d = new Date(ms);
  const sameDay = d.toDateString() === new Date().toDateString();
  return sameDay
    ? d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })
    : d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}

/** The folder and all folders below it. */
export function descendants(cats: Category[], id: number): Set<number> {
  const out = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const c of cats) if (c.parentId !== null && out.has(c.parentId) && !out.has(c.id)) { out.add(c.id); grew = true; }
  }
  return out;
}

/** Folder options for a <select>, indented by depth. */
export function folderOptions(cats: Category[]): { id: number; label: string }[] {
  const out: { id: number; label: string }[] = [];
  const walk = (parent: number | null, depth: number) => {
    for (const c of cats.filter((c) => c.parentId === parent)) {
      out.push({ id: c.id, label: "   ".repeat(depth) + c.name });
      walk(c.id, depth + 1);
    }
  };
  walk(null, 0);
  return out;
}

/** Search snippets mark matches with \u0001…\u0002; escape everything else before highlighting. */
export function highlight(s: string) {
  const esc = s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  return esc.replace(/\u0001/g, "<mark>").replace(/\u0002/g, "</mark>");
}

export function genPassword(length: number, sets: { lower: boolean; upper: boolean; digits: boolean; symbols: boolean }) {
  const chars =
    (sets.lower ? "abcdefghijkmnopqrstuvwxyz" : "") +
    (sets.upper ? "ABCDEFGHJKLMNPQRSTUVWXYZ" : "") +
    (sets.digits ? "23456789" : "") +
    (sets.symbols ? "!@#$%^&*()-_=+[]{};:,.?" : "");
  if (!chars) return "";
  // Rejection sampling keeps every character equally likely.
  const limit = Math.floor(2 ** 32 / chars.length) * chars.length;
  const buf = new Uint32Array(1);
  let out = "";
  while (out.length < length) {
    crypto.getRandomValues(buf);
    if (buf[0] < limit) out += chars[buf[0] % chars.length];
  }
  return out;
}
