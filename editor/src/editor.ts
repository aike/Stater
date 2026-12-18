import { EditorView, basicSetup } from "codemirror";
import { javascript } from "@codemirror/lang-javascript";
import { oneDark } from "@codemirror/theme-one-dark";
import { EditorState, Prec, StateEffect, StateField, type Extension } from "@codemirror/state";
import { Decoration, type DecorationSet, keymap, type KeyBinding } from "@codemirror/view";

// ---- 評価範囲のフラッシュ ----

const flashEffect = StateEffect.define<{ from: number; to: number } | null>();

const flashField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    deco = deco.map(tr.changes);
    for (const e of tr.effects) {
      if (e.is(flashEffect)) {
        deco = e.value && e.value.to > e.value.from
          ? Decoration.set([Decoration.mark({ class: "lc-flash" }).range(e.value.from, e.value.to)])
          : Decoration.none;
      }
    }
    return deco;
  },
  provide: (f) => EditorView.decorations.from(f),
});

export function flash(view: EditorView, from: number, to: number, ms = 220) {
  view.dispatch({ effects: flashEffect.of({ from, to }) });
  setTimeout(() => view.dispatch({ effects: flashEffect.of(null) }), ms);
}

// ---- エラー行 ----

const errorLineEffect = StateEffect.define<number | null>(); // 1 始まりの行番号

const errorLineField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    deco = deco.map(tr.changes);
    for (const e of tr.effects) {
      if (e.is(errorLineEffect)) {
        const n = e.value;
        if (n == null || n < 1 || n > tr.state.doc.lines) {
          deco = Decoration.none;
        } else {
          const line = tr.state.doc.line(n);
          deco = Decoration.set([Decoration.line({ class: "lc-error-line" }).range(line.from)]);
        }
      }
    }
    return deco;
  },
  provide: (f) => EditorView.decorations.from(f),
});

export function setErrorLine(view: EditorView, line: number | null) {
  view.dispatch({ effects: errorLineEffect.of(line) });
}

// ---- 評価範囲の決定 ----

/** カーソル位置を含む、空行で区切られたブロック */
export function blockRangeAt(state: EditorState, pos: number): { from: number; to: number } {
  const doc = state.doc;
  let start = doc.lineAt(pos).number;
  let end = start;
  const blank = (n: number) => doc.line(n).text.trim() === "";
  if (blank(start)) return { from: doc.line(start).from, to: doc.line(start).to };
  while (start > 1 && !blank(start - 1)) start--;
  while (end < doc.lines && !blank(end + 1)) end++;
  return { from: doc.line(start).from, to: doc.line(end).to };
}

// ---- フォントサイズ ----

let fontSize = 16;
export function changeFontSize(delta: number) {
  fontSize = Math.min(48, Math.max(9, fontSize + delta));
  document.documentElement.style.setProperty("--font-size", `${fontSize}px`);
}

// ---- 生成 ----

export interface EditorOptions {
  parent: HTMLElement;
  doc: string;
  keys: KeyBinding[];
  onChange: () => void;
  extra?: Extension[];
}

let extensions: Extension[] = [];

export function createEditor(opts: EditorOptions): EditorView {
  extensions = [
    Prec.highest(keymap.of(opts.keys)),
    basicSetup,
    javascript(),
    oneDark,
    flashField,
    errorLineField,
    ...(opts.extra ?? []),
    EditorView.updateListener.of((u) => {
      if (u.docChanged) opts.onChange();
    }),
  ];
  return new EditorView({
    parent: opts.parent,
    state: EditorState.create({ doc: opts.doc, extensions }),
  });
}

/** 別ファイルを開いたとき。Undo 履歴もリセットするため state ごと作り直す */
export function replaceDoc(view: EditorView, text: string) {
  view.setState(EditorState.create({ doc: text, extensions }));
}
