import { type ChangeSet, MapMode } from "@codemirror/state";

/** 位置の単位（protocol.md §4.1）。エディタ内部（CodeMirror）は常に UTF-16 */
export type PositionEncoding = "utf-8" | "utf-16";

export interface Range {
  from: number;
  to: number;
}

/** UTF-8 のバイト位置 → UTF-16 の位置 */
export function utf8ToUtf16(text: string, byte: number): number {
  let b = 0;
  for (let i = 0; i < text.length; i++) {
    if (b >= byte) return i;
    const c = text.charCodeAt(i);
    if (c < 0x80) b += 1;
    else if (c < 0x800) b += 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < text.length) {
      b += 4;
      i++;
    } else b += 3;
  }
  return text.length;
}

/** UTF-16 の位置 → UTF-8 のバイト位置 */
export function utf16ToUtf8(text: string, pos: number): number {
  let b = 0;
  const end = Math.min(pos, text.length);
  for (let i = 0; i < end; i++) {
    const c = text.charCodeAt(i);
    if (c < 0x80) b += 1;
    else if (c < 0x800) b += 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < text.length) {
      b += 4;
      i++;
    } else b += 3;
  }
  return b;
}

const HISTORY = 200;
const TEXTS = 50;

/**
 * 文書の版（docVersion）と、版の間の位置変換（protocol.md §4.2, §4.3）。
 * エンジンの返す位置は「どの版の、どの単位の位置か」が決まっているので、
 * 送った版のテキストで単位を変換し、その後の編集履歴で現在位置に写す。
 */
export class DocVersions {
  version = 1;
  /** history[i].changes を適用すると history[i].version になる */
  private history: { version: number; changes: ChangeSet }[] = [];
  /** エンジンへ送った版のテキスト */
  private texts = new Map<number, string>();

  reset() {
    this.version = 1;
    this.history = [];
    this.texts.clear();
  }

  record(changes: ChangeSet) {
    this.version++;
    this.history.push({ version: this.version, changes });
    if (this.history.length > HISTORY) this.history.splice(0, this.history.length - HISTORY);
  }

  remember(text: string): number {
    this.texts.set(this.version, text);
    if (this.texts.size > TEXTS) {
      const oldest = Math.min(...this.texts.keys());
      this.texts.delete(oldest);
    }
    return this.version;
  }

  textAt(version: number): string | undefined {
    return this.texts.get(version);
  }

  /** 版 v での位置（UTF-16）を現在の位置へ。削除で消えた・履歴にない場合は null */
  mapToCurrent(pos: number, v: number, assoc: -1 | 1): number | null {
    if (v === this.version) return pos;
    if (v > this.version) return null;
    if (this.history.length === 0 || this.history[0].version > v + 1) return null;
    let p: number | null = pos;
    for (const h of this.history) {
      if (h.version <= v) continue;
      p = h.changes.mapPos(p, assoc, MapMode.TrackDel);
      if (p === null) return null;
    }
    return p;
  }

  /** エンジンの範囲（版 v、単位 enc）→ 現在の範囲（UTF-16）。変換できなければ null */
  rangeToCurrent(r: Range, v: number, enc: PositionEncoding): Range | null {
    const text = this.texts.get(v);
    if (text === undefined) return null;
    const conv = (n: number) => (enc === "utf-8" ? utf8ToUtf16(text, n) : Math.min(n, text.length));
    const from16 = conv(r.from);
    const to16 = conv(r.to);
    const from = this.mapToCurrent(from16, v, 1);
    const to = this.mapToCurrent(to16, v, -1);
    if (from === null || to === null) return null;
    if (to < from) return from16 === to16 ? { from, to: from } : null;
    return { from, to };
  }

  /** 現在の位置（UTF-16）→ エンジンへ送る単位 */
  toEngine(text: string, pos: number, enc: PositionEncoding): number {
    return enc === "utf-8" ? utf16ToUtf8(text, pos) : pos;
  }
}
