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
  /** 入れ子のブロック（Stater ではレーン。ミュート・ソロの単位）の親 */
  parent: string | null;
  /** ミキサーのトラック（Stater ではレーンとバス）。ミュートでき、レベルメーターを持つ */
  mixer: boolean;
  /** このブロックが使っている定義のブロック（Stater ではステートが使う def lane）。書き換えたら「変更あり」 */
  uses: string[];
}

interface BlocksValue {
  blocks: BlockView[];
  /** 最後に評価が成功したときのブロック本文（「変更あり」の判定用） */
  evaluated: Map<string, string>;
  /** 評価後に編集されたブロック */
  modified: Set<string>;
}

/** エンジンのセッションの状態（ヘッダの表示用。protocol.md §6.4 の拡張） */
export interface SessionInfo {
  /** ソロ中の子ブロック */
  solo: string | null;
  /** 予約中の遷移 */
  /** 予約中の遷移。blockId が null なら無名のステート（無音）へのフェードアウト */
  next: { blockId: string | null; atBeat: number } | null;
  /** 見出し（エンジンが hello で知らせる。Stater なら state / lane） */
  labels: { player: string; child: string };
  /** 再生位置（protocol.md §10.1 の transport。拡張の loopCount など） */
  /** 小節が変わるたびに変わる値だけを持つ（毎秒の時計合わせでヘッダを作り直さないように） */
  position: { state: string; loopCount: number; bar: number; loopBars: number; tempo: number; barStartBeat: number; beatsPerBar: number } | null;
}

export const setSessionInfo = StateEffect.define<Partial<SessionInfo>>();

export const sessionInfoField = StateField.define<SessionInfo>({
  create: () => ({ solo: null, next: null, labels: { player: "player", child: "part" }, position: null }),
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setSessionInfo)) value = { ...value, ...e.value };
    return value;
  },
});

export const setBlocks = StateEffect.define<BlockView[]>();
export const setBlockStates = StateEffect.define<Record<string, BlockView["state"]>>();
export const markEvaluated = StateEffect.define<Record<string, string>>();
export const clearBlocks = StateEffect.define<null>();

/** 「変更あり」の判定に使う本文：ブロック自身と、使っている定義のブロック（def lane）の本文 */
export function blockSignature(state: EditorState, b: BlockView, blocks: BlockView[]): string {
  let s = state.sliceDoc(b.from, b.to);
  for (const id of b.uses) {
    const d = blocks.find((x) => x.id === id && x.parent === null);
    s += "\u0000" + (d ? state.sliceDoc(d.from, d.to) : "");
  }
  return s;
}

function computeModified(state: EditorState, blocks: BlockView[], evaluated: Map<string, string>): Set<string> {
  const out = new Set<string>();
  for (const b of blocks) {
    const ev = evaluated.get(b.id);
    if (ev !== undefined && ev !== blockSignature(state, b, blocks)) out.add(b.id);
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

/** トップレベルのブロック（評価の単位） */
export function blocksOf(state: EditorState): BlockView[] {
  return state.field(blocksField).blocks.filter((b) => b.parent === null);
}

/** 範囲に重なるトップレベルのブロック。from == to なら、その位置を含むブロック */
export function blocksInRange(state: EditorState, from: number, to: number): BlockView[] {
  return blocksOf(state).filter((b) => (from === to ? b.from <= from && from <= b.to : b.from < to && from < b.to));
}

/** 位置を含む子ブロック（レーン） */
export function childBlockAt(state: EditorState, pos: number): BlockView | null {
  return state.field(blocksField).blocks.find((b) => b.parent !== null && b.from <= pos && pos <= b.to) ?? null;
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
  idle: "not evaluated / stopped",
  live: "live",
  muted: "muted",
  error: "error",
  pending: "pending",
};

const blockGutter = gutter({
  class: "lc-block-gutter",
  lineMarker(view, line) {
    const v = view.state.field(blocksField);
    const overlaps = (b: BlockView) => b.from <= line.to && line.from <= b.to && b.to > b.from;
    const b = v.blocks.find((b) => b.parent === null && overlaps(b));
    if (!b) return null;
    const modified = v.modified.has(b.id);
    // ミュート中のレーンの行は灰色にする
    const lane = v.blocks.find((c) => c.parent === b.id && overlaps(c));
    const shown = lane?.state === "muted" ? lane : b;
    const cls = `lc-bm-${shown.state}${modified ? " lc-bm-modified" : ""}`;
    const title = `${shown.id}: ${STATE_LABEL[shown.state]}${modified ? " (changed since last eval)" : ""}`;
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
  const ranges = view.state.field(blocksField).blocks
    .filter((b) => ids.includes(b.id))
    .map((b) => ({ from: b.from, to: b.to }));
  if (ranges.length === 0) return;
  view.dispatch({ effects: appliedFlash.of(ranges) });
  setTimeout(() => view.dispatch({ effects: appliedFlash.of(null) }), ms);
}

/** 再生用のトップレベルのブロック（Stater ではステート）。文書の順 */
export function playersOf(state: EditorState): BlockView[] {
  // ミキサーのトラック（Stater のバス）は除く
  return blocksOf(state).filter((b) => b.kind === "player" && !b.mixer);
}

/** 評価が一度でも成功したか（エンジンが知っているか） */
export function isEvaluated(state: EditorState, id: string): boolean {
  return state.field(blocksField).evaluated.has(id);
}

/** トップレベルのミキサーのトラック（Stater ではバス） */
export function topTracksOf(state: EditorState): BlockView[] {
  return blocksOf(state).filter((b) => b.mixer);
}

export function childrenOf(state: EditorState, parent: string): BlockView[] {
  return state.field(blocksField).blocks.filter((b) => b.parent === parent);
}

export function blocksExtension(): Extension {
  return [sessionInfoField, blocksField, blockGutter, appliedField];
}
