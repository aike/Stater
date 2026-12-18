import { type EditorState, RangeSet, StateEffect, StateField, type Extension } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, GutterMarker, gutter } from "@codemirror/view";

/** エンジンが報告したブロック（protocol.md §6.1）。位置は現在の文書の UTF-16 */
export interface BlockView {
  id: string;
  name: string | null;
  kind: "player" | "definition" | "setup";
  state: "idle" | "live" | "muted" | "error" | "pending";
  from: number;
  to: number;
}

interface BlocksValue {
  blocks: BlockView[];
  /** 最後に評価が成功したときのブロック本文（「変更あり」の判定用） */
  evaluated: Map<string, string>;
  /** 評価後に編集されたブロック */
  modified: Set<string>;
}

export const setBlocks = StateEffect.define<BlockView[]>();
export const setBlockStates = StateEffect.define<Record<string, BlockView["state"]>>();
export const markEvaluated = StateEffect.define<Record<string, string>>();
export const clearBlocks = StateEffect.define<null>();

function computeModified(state: EditorState, blocks: BlockView[], evaluated: Map<string, string>): Set<string> {
  const out = new Set<string>();
  for (const b of blocks) {
    const ev = evaluated.get(b.id);
    if (ev !== undefined && ev !== state.sliceDoc(b.from, b.to)) out.add(b.id);
  }
  return out;
}

export const blocksField = StateField.define<BlocksValue>({
  create: () => ({ blocks: [], evaluated: new Map(), modified: new Set() }),
  update(value, tr) {
    let { blocks, evaluated } = value;
    let changed = false;
    if (tr.docChanged) {
      blocks = blocks.map((b) => {
        const from = tr.changes.mapPos(b.from, 1);
        const to = Math.max(from, tr.changes.mapPos(b.to, -1));
        return { ...b, from, to };
      });
      changed = true;
    }
    for (const e of tr.effects) {
      if (e.is(setBlocks)) {
        blocks = e.value;
        changed = true;
      } else if (e.is(setBlockStates)) {
        blocks = blocks.map((b) => (e.value[b.id] ? { ...b, state: e.value[b.id] } : b));
        changed = true;
      } else if (e.is(markEvaluated)) {
        evaluated = new Map(evaluated);
        for (const [id, text] of Object.entries(e.value)) evaluated.set(id, text);
        changed = true;
      } else if (e.is(clearBlocks)) {
        blocks = [];
        evaluated = new Map();
        changed = true;
      }
    }
    if (!changed) return value;
    return { blocks, evaluated, modified: computeModified(tr.state, blocks, evaluated) };
  },
});

export function blocksOf(state: EditorState): BlockView[] {
  return state.field(blocksField).blocks;
}

/** 範囲に重なるブロック。from == to なら、その位置を含むブロック */
export function blocksInRange(state: EditorState, from: number, to: number): BlockView[] {
  return blocksOf(state).filter((b) => (from === to ? b.from <= from && from <= b.to : b.from < to && from < b.to));
}

// ---- ガター（protocol.md §6.1：live 緑 / muted 灰 / error 赤 / pending 点滅 / 変更あり） ----

class BlockMarker extends GutterMarker {
  constructor(
    readonly cls: string,
    readonly title: string,
  ) {
    super();
  }
  eq(other: BlockMarker) {
    return other.cls === this.cls && other.title === this.title;
  }
  toDOM() {
    const el = document.createElement("div");
    el.className = `lc-bm ${this.cls}`;
    el.title = this.title;
    return el;
  }
}

const STATE_LABEL: Record<BlockView["state"], string> = {
  idle: "未評価／停止中",
  live: "反映済み",
  muted: "ミュート",
  error: "エラー",
  pending: "反映待ち",
};

const blockGutter = gutter({
  class: "lc-block-gutter",
  lineMarker(view, line) {
    const v = view.state.field(blocksField);
    const b = v.blocks.find((b) => b.from <= line.to && line.from <= b.to && b.to > b.from);
    if (!b) return null;
    const modified = v.modified.has(b.id);
    const cls = `lc-bm-${b.state}${modified ? " lc-bm-modified" : ""}${line.from <= b.from ? " lc-bm-first" : ""}`;
    const title = `${b.id}: ${STATE_LABEL[b.state]}${modified ? "（評価後に変更あり）" : ""}`;
    return new BlockMarker(cls, title);
  },
  lineMarkerChange: (u) => u.startState.field(blocksField) !== u.state.field(blocksField),
  initialSpacer: () => new BlockMarker("lc-bm-idle", ""),
});

// ---- 反映時のフラッシュ（eval/applied） ----

const appliedFlash = StateEffect.define<{ from: number; to: number }[] | null>();

const appliedField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    deco = deco.map(tr.changes);
    for (const e of tr.effects) {
      if (e.is(appliedFlash)) {
        deco = e.value
          ? RangeSet.of(
              e.value.filter((r) => r.to > r.from).map((r) => Decoration.mark({ class: "lc-applied" }).range(r.from, r.to)),
              true,
            )
          : Decoration.none;
      }
    }
    return deco;
  },
  provide: (f) => EditorView.decorations.from(f),
});

export function flashApplied(view: EditorView, ids: string[], ms = 350) {
  const ranges = blocksOf(view.state)
    .filter((b) => ids.includes(b.id))
    .map((b) => ({ from: b.from, to: b.to }));
  if (ranges.length === 0) return;
  view.dispatch({ effects: appliedFlash.of(ranges) });
  setTimeout(() => view.dispatch({ effects: appliedFlash.of(null) }), ms);
}

export function blocksExtension(): Extension {
  return [blocksField, blockGutter, appliedField];
}
