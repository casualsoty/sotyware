// Editing a note's Markdown in a textarea (ADR-052): shared by the
// overlay's page and the dashboard's Notes page, so both format, continue
// lists and insert emojis the same way. The text rules themselves are in
// noteMarkdown.ts; this module applies them to a textarea and reads its
// keys.
import { emojiInsert, type Emoji } from "./noteEmoji";
import {
  continueList,
  indentLines,
  insertLink,
  lineAt,
  setLineKind,
  toggleTask,
  toggleWrap,
  type Edit,
  type LineKind,
} from "./noteMarkdown";

export type FormatKind = "bold" | "italic" | "strike" | "code" | "link" | LineKind;

/** The formatting bar's buttons: what they do, their icon, their name. */
export const FORMATS = [
  ["heading", "heading", "Heading"],
  ["bold", "bold", "Bold (Ctrl+B)"],
  ["italic", "italic", "Italic (Ctrl+I)"],
  ["strike", "strike", "Strikethrough (Ctrl+Shift+X)"],
  ["bullet", "list-bullet", "Bulleted list"],
  ["number", "list-number", "Numbered list"],
  ["task", "checklist", "Checklist (Ctrl+Enter ticks an item)"],
  ["link", "link", "Link (Ctrl+K)"],
] as const;

/** Applies an edit through the browser's own typing where it can, so
 * Undo still works; returns the textarea's text afterwards. */
export function applyEdit(t: HTMLTextAreaElement, edit: Edit): string {
  const old = t.value;
  let from = 0;
  while (from < old.length && from < edit.value.length && old[from] === edit.value[from]) {
    from += 1;
  }
  let tail = 0;
  while (
    tail < old.length - from &&
    tail < edit.value.length - from &&
    old[old.length - 1 - tail] === edit.value[edit.value.length - 1 - tail]
  ) {
    tail += 1;
  }
  t.setSelectionRange(from, old.length - tail);
  const insert = edit.value.slice(from, edit.value.length - tail);
  const typed = typeof document.execCommand === "function" && document.execCommand("insertText", false, insert);
  if (!typed || t.value !== edit.value) {
    t.value = edit.value;
  }
  t.setSelectionRange(edit.start, edit.end);
  return t.value;
}

/** What a formatting button or shortcut does to the selection. */
export function formatEdit(t: HTMLTextAreaElement, kind: FormatKind): Edit {
  const [s, e] = [t.selectionStart, t.selectionEnd];
  const marks: Record<string, string> = { bold: "**", italic: "*", strike: "~~", code: "`" };
  const mark = marks[kind];
  return mark !== undefined ? toggleWrap(t.value, s, e, mark) : kind === "link" ? insertLink(t.value, s, e) : setLineKind(t.value, s, e, kind as LineKind);
}

/** Types the emoji's shortcode over the selection. */
export function emojiEdit(t: HTMLTextAreaElement, emoji: Emoji): Edit {
  const [s, e] = [t.selectionStart, t.selectionEnd];
  const insert = emojiInsert(t.value, s, emoji.id);
  const at = s + insert.length;
  return { value: t.value.slice(0, s) + insert + t.value.slice(e), start: at, end: at };
}

/** What a key pressed in the editor asks for. */
export type EditorKey = { kind: "escape" } | { kind: "format"; format: FormatKind } | { kind: "edit"; edit: Edit } | null;

/** Reads a key pressed in the editor: Escape, a formatting shortcut, or
 * an edit (Ctrl+Enter ticks the item, Enter continues a list, Tab
 * indents). `null`: the browser's own handling. */
export function editorKey(e: KeyboardEvent, t: HTMLTextAreaElement): EditorKey {
  const mod = e.ctrlKey || e.metaKey;
  const key = e.key.toLowerCase();
  if (e.key === "Escape") {
    return { kind: "escape" };
  }
  let edit: Edit | null = null;
  if (e.key === "Enter" && mod) {
    const v = toggleTask(t.value, lineAt(t.value, t.selectionStart));
    edit = v === t.value ? null : { value: v, start: t.selectionStart, end: t.selectionEnd };
  } else if (e.key === "Enter" && !e.shiftKey && !e.altKey && t.selectionStart === t.selectionEnd) {
    edit = continueList(t.value, t.selectionStart);
  } else if (e.key === "Tab" && !mod && !e.altKey) {
    edit = indentLines(t.value, t.selectionStart, t.selectionEnd, e.shiftKey);
  } else if (mod && !e.altKey && !e.shiftKey && (key === "b" || key === "i" || key === "k")) {
    return { kind: "format", format: key === "b" ? "bold" : key === "i" ? "italic" : "link" };
  } else if (mod && e.shiftKey && !e.altKey && key === "x") {
    return { kind: "format", format: "strike" };
  }
  return edit === null ? null : { kind: "edit", edit };
}
