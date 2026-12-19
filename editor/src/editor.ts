import { EditorView, basicSetup } from "codemirror";
import { stater } from "./lang/stater";
import { oneDark } from "@codemirror/theme-one-dark";
import { indentLess, insertTab } from "@codemirror/commands";
import { indentUnit } from "@codemirror/language";
import { EditorState, Prec, StateEffect, StateField, type Extension } from "@codemirror/state";
import { blocksExtension } from "./blocks";
import { Decoration, type DecorationSet, keymap, type KeyBinding, type ViewUpdate } from "@codemirror/view";

// ---- 評価範囲のフラッシュ ----

const flashEffect = StateEffect.define<{ from: number; to: number }[] | null>();

const flashField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    deco = deco.map(tr.changes);
    for (const e of tr.effects) {
      if (e.is(flashEffect)) {
        const ranges = (e.value ?? []).filter((r) => r.to > r.from);
        deco = ranges.length
          ? Decoration.set(ranges.map((r) => Decoration.mark({ class: "lc-flash" }).range(r.from, r.to)), true)
          : Decoration.none;
      }
    }
    return deco;
  },
  provide: (f) => EditorView.decorations.from(f),
});

export function flash(view: EditorView, ranges: { from: number; to: number }[], ms = 220) {
  view.dispatch({ effects: flashEffect.of(ranges) });
  setTimeout(() => view.dispatch({ effects: flashEffect.of(null) }), ms);
}

// ---- 生成 ----

export interface EditorOptions {
  parent: HTMLElement;
  doc: string;
  keys: KeyBinding[];
  onUpdate: (u: ViewUpdate) => void;
  extra?: Extension[];
}

let extensions: Extension[] = [];

export function createEditor(opts: EditorOptions): EditorView {
  extensions = [
    Prec.highest(keymap.of(opts.keys)),
    basicSetup,
    // Tab はフォーカス移動ではなくタブ文字（幅 4）を入れる。複数行を選んでいるときは行ごと字下げ
    keymap.of([
      { key: "Tab", run: insertTab, preventDefault: true },
      { key: "Shift-Tab", run: indentLess, preventDefault: true },
    ]),
    EditorState.tabSize.of(4),
    indentUnit.of("\t"),
    stater(),
    oneDark,
    flashField,
    blocksExtension(),
    ...(opts.extra ?? []),
    EditorView.updateListener.of((u) => opts.onUpdate(u)),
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
