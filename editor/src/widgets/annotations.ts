/**
 * コメント注釈 `/*@knob ...*\/` の解析。エンジン非依存。
 *
 *   <数値> /*@knob <min> <max> [name=<id>] [curve=lin|exp] [step=<n>]*\/
 */

export type Curve = "lin" | "exp";

export interface KnobSpec {
  kind: "knob";
  id: string;
  min: number;
  max: number;
  curve: Curve;
  step: number | null;
  value: number;
  /** 数値リテラルの範囲（文書内オフセット） */
  numFrom: number;
  numTo: number;
  /** 注釈コメントの範囲 */
  from: number;
  to: number;
}

export interface InvalidAnnotation {
  kind: "invalid";
  message: string;
  from: number;
  to: number;
}

export type Annotation = KnobSpec | InvalidAnnotation;

// 改行を含まない 1 行の注釈のみ対象（行番号がずれないことを保証するため）
const COMMENT_RE = /\/\*@knob\b([^*\n]*)\*\//g;
const NUMBER_BEFORE_RE = /(-?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)\s*$/;

export function parseAnnotations(text: string): Annotation[] {
  const out: Annotation[] = [];
  let autoIndex = 0;
  for (const m of text.matchAll(COMMENT_RE)) {
    const from = m.index!;
    const to = from + m[0].length;
    const fail = (message: string) => out.push({ kind: "invalid", message, from, to });

    // 直前の数値リテラル（同じ行の中だけ見る）
    const lineStart = text.lastIndexOf("\n", from - 1) + 1;
    const before = text.slice(lineStart, from);
    // `//` コメントや文字列の中に書かれた注釈は対象外
    if (inCommentOrString(before)) continue;
    const nm = NUMBER_BEFORE_RE.exec(before);
    if (!nm) {
      fail("@knob の直前に数値リテラルがありません");
      continue;
    }
    let numText = nm[1];
    let numFrom = lineStart + nm.index;
    // `x-0.5` のような二項演算の `-` は数値に含めない
    if (numText.startsWith("-")) {
      const prev = before.slice(0, nm.index).trimEnd().slice(-1);
      if (prev && !/[(,[=:+\-*/?!&|<>{]/.test(prev)) {
        numText = numText.slice(1);
        numFrom += 1;
      }
    }
    // 識別子の一部（a1 など）は対象外
    const charBefore = text[numFrom - 1];
    if (charBefore && /[\w$.]/.test(charBefore)) {
      fail("@knob の直前に数値リテラルがありません");
      continue;
    }
    const numTo = numFrom + numText.length;

    const args = m[1].trim().split(/\s+/).filter(Boolean);
    const positional: number[] = [];
    const opts: Record<string, string> = {};
    for (const a of args) {
      const eq = a.indexOf("=");
      if (eq > 0) opts[a.slice(0, eq)] = a.slice(eq + 1);
      else positional.push(Number(a));
    }
    const [min = 0, max = 1] = positional;
    if (!Number.isFinite(min) || !Number.isFinite(max) || min === max) {
      fail("@knob の min / max が不正です");
      continue;
    }
    let curve: Curve = opts.curve === "exp" ? "exp" : "lin";
    if (curve === "exp" && (min <= 0 || max <= 0)) curve = "lin"; // 対数カーブは正の範囲のみ
    const step = opts.step != null && Number(opts.step) > 0 ? Number(opts.step) : null;
    const id = opts.name && /^[\w.-]+$/.test(opts.name) ? opts.name : `k${autoIndex}`;
    autoIndex++;

    out.push({
      kind: "knob",
      id,
      min,
      max,
      curve,
      step,
      value: Number(numText),
      numFrom,
      numTo,
      from,
      to,
    });
  }
  return out;
}

/** 行頭から注釈直前までを走査し、行コメント中または文字列中かを判定（簡易） */
function inCommentOrString(linePrefix: string): boolean {
  let quote: string | null = null;
  let blockComment = false;
  for (let i = 0; i < linePrefix.length; i++) {
    const c = linePrefix[i];
    if (blockComment) {
      if (c === "*" && linePrefix[i + 1] === "/") {
        blockComment = false;
        i++;
      }
    } else if (quote) {
      if (c === "\\") i++;
      else if (c === quote) quote = null;
    } else if (c === "/" && linePrefix[i + 1] === "/") {
      return true;
    } else if (c === "/" && linePrefix[i + 1] === "*") {
      blockComment = true;
      i++;
    } else if (c === '"' || c === "'" || c === "`") {
      quote = c;
    }
  }
  return quote !== null || blockComment;
}

// ---- 値 ⇔ 正規化位置 (0..1) ----

export function toNorm(k: Pick<KnobSpec, "min" | "max" | "curve">, v: number): number {
  const lo = Math.min(k.min, k.max);
  const hi = Math.max(k.min, k.max);
  v = Math.min(hi, Math.max(lo, v));
  const n =
    k.curve === "exp"
      ? Math.log(v / k.min) / Math.log(k.max / k.min)
      : (v - k.min) / (k.max - k.min);
  return Math.min(1, Math.max(0, n));
}

export function fromNorm(k: Pick<KnobSpec, "min" | "max" | "curve" | "step">, n: number): number {
  n = Math.min(1, Math.max(0, n));
  let v = k.curve === "exp" ? k.min * Math.pow(k.max / k.min, n) : k.min + (k.max - k.min) * n;
  if (k.step) v = Math.round(v / k.step) * k.step;
  return v;
}

/** 範囲・step から小数桁を決めて整形 */
export function formatValue(k: Pick<KnobSpec, "min" | "max" | "step" | "curve">, v: number): string {
  let digits: number;
  if (k.step) {
    const s = String(k.step);
    digits = s.includes(".") ? s.length - s.indexOf(".") - 1 : 0;
  } else {
    const span = Math.abs(k.max - k.min);
    // exp カーブで小さい値の付近は細かく
    const scale = k.curve === "exp" ? Math.min(span, Math.abs(v) * 10) : span;
    digits = scale >= 100 ? 0 : scale >= 10 ? 1 : scale > 1 ? 2 : 3;
  }
  return Number(v.toFixed(digits)).toString();
}
