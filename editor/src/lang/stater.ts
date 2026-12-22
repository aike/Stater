import { HighlightStyle, LanguageSupport, StreamLanguage, type StreamParser, StringStream, syntaxHighlighting } from "@codemirror/language";
import { tags as t } from "@lezer/highlight";

/**
 * Stater の構文ハイライト（エディタ側の簡単な字句解析。意味の解析はしない）。
 * 字句の規則は crates/stater-core/src/lang/lexer.rs に合わせる。
 */

const DECL = new Set(["state", "lane", "bus", "fn"]);
const KEYWORDS = new Set(["let", "on", "tempo", "entry", "samples", "loop_bars", "pattern", "rate", "voice", "poly", "mono", "glide", "gate", "seed", "and", "or", "not"]);
const TRANSITIONS = new Set(["goto", "fadeto"]);
const ATOMS = new Set(["true", "false", "out", "immediate", "loop_end", "bar", "lin", "exp", "oneshot", "loop"]);
const NAMESPACES = new Set(["osc", "filter", "eg", "fx", "lfo", "ramp", "meter", "synth"]);
const BUILTINS = new Set(["knob", "beat", "seq", "euclidean", "sample", "gain", "pan", "send", "random", "choose", "prob", "choice", "chords", "scale"]);
const SPECIAL = new Set(["loop_count", "elapsed", "vel", "note", "step"]);
const TIME_UNITS = /^(bars|bar|beats|beat|steps|step|ms|s)\b/;

export interface StaterState {
  /** ブロックコメントの中 */
  inComment: boolean;
  /** 直前の語が state / lane / bus / fn（次の名前を定義として塗る） */
  expectName: boolean;
  /** 直前が名前空間と `.`（次の語をノード名として塗る） */
  afterNamespace: boolean;
}

function isPitch(w: string): boolean {
  return /^[a-gA-G](s|b)?-?\d+$/.test(w);
}

export const staterParser: StreamParser<StaterState> = {
  name: "stater",
  startState: () => ({ inComment: false, expectName: false, afterNamespace: false }),
  copyState: (s) => ({ ...s }),

  token(stream: StringStream, state: StaterState): string | null {
    if (state.inComment) {
      if (stream.skipTo("*/")) {
        stream.pos += 2;
        state.inComment = false;
      } else stream.skipToEnd();
      return "comment";
    }
    if (stream.eatSpace()) return null;

    if (stream.match("//")) {
      stream.skipToEnd();
      return "lineComment";
    }
    if (stream.match("/*")) {
      if (stream.skipTo("*/")) stream.pos += 2;
      else {
        stream.skipToEnd();
        state.inComment = true;
      }
      return "comment";
    }
    if (stream.peek() === '"') {
      stream.next();
      while (!stream.eol()) {
        const c = stream.next();
        if (c === "\\") stream.next();
        else if (c === '"') break;
      }
      return "string";
    }

    // 数・拍子（1/16）・時間（2bars, 300ms）
    if (stream.match(/^\d+\/\d+/)) return "number";
    if (stream.match(/^\d+(\.\d+)?/)) {
      if (stream.match(TIME_UNITS)) return "unit";
      return "number";
    }

    if (stream.match("|>") || stream.match("=>")) return "operator";
    if (stream.match("..")) return "operator";
    if (stream.match(/^(==|!=|>=|<=|[<>=+\-*/%])/)) return "operator";
    if (stream.eat("~")) return "atom";
    if (stream.match(/^[{}()[\]]/)) return "bracket";
    if (stream.eat(",")) return "separator";
    if (stream.eat(".")) return "punctuation";
    if (stream.eat(":")) return "punctuation";

    // 音名（g#4）と和音の名前（c4'm7）はまとめて 1 つの音として塗る
    if (stream.match(/^[a-gA-G](#|s|b)?-?\d+(?:'[A-Za-z0-9#]*|(?![A-Za-z0-9_]))/)) return "atom";

    const m = stream.match(/^[A-Za-z_][A-Za-z0-9_]*/) as RegExpMatchArray | null;
    if (m) {
      const w = m[0];
      if (state.expectName) {
        state.expectName = false;
        return "typeName";
      }
      if (state.afterNamespace) {
        state.afterNamespace = false;
        return "variableName.function";
      }
      // `def lane 名前`：def の後の lane が名前を待つ
      if (w === "def") return "definitionKeyword";
      if (DECL.has(w)) {
        state.expectName = true;
        return "definitionKeyword";
      }
      if (TRANSITIONS.has(w)) return "controlKeyword";
      if (KEYWORDS.has(w)) return "keyword";
      // 名前空間（osc.saw の osc）
      if (NAMESPACES.has(w) && stream.peek() === ".") {
        state.afterNamespace = true;
        return "namespace";
      }
      // 引数名やプロパティ（cutoff: / loop_bars:）
      if (/^\s*:/.test(stream.string.slice(stream.pos)) && !/^\s*::/.test(stream.string.slice(stream.pos))) return "propertyName";
      if (isPitch(w) || /^n\d+$/.test(w)) return "atom";
      if (ATOMS.has(w)) return "atom";
      if (SPECIAL.has(w)) return "variableName.special";
      if (BUILTINS.has(w)) return "variableName.function";
      if (stream.peek() === "(") return "variableName.function";
      return "variableName";
    }
    stream.next();
    return null;
  },

  languageData: {
    commentTokens: { line: "//", block: { open: "/*", close: "*/" } },
    closeBrackets: { brackets: ["(", "[", "{", '"'] },
  },
};

/** 1 行ずつ字句に分ける（テスト用）。返すのは [テキスト, 種類] の列 */
export function tokenize(text: string): [string, string][] {
  const state = staterParser.startState!(2);
  const out: [string, string][] = [];
  for (const line of text.split("\n")) {
    const s = new StringStream(line, 4, 2);
    while (!s.eol()) {
      const start = s.pos;
      const kind = staterParser.token(s, state);
      if (s.pos === start) s.next();
      if (kind) out.push([line.slice(start, s.pos), kind]);
    }
  }
  return out;
}

export const staterLanguage = StreamLanguage.define(staterParser);

/** oneDark に足りない部分を補う */
const extraStyle = HighlightStyle.define([
  { tag: t.unit, color: "#d19a66" },
  { tag: t.namespace, color: "#56b6c2" },
  { tag: t.definitionKeyword, color: "#c678dd", fontWeight: "bold" },
  { tag: t.controlKeyword, color: "#e5c07b", fontWeight: "bold" },
  { tag: t.special(t.variableName), color: "#e06c75", fontStyle: "italic" },
  { tag: t.atom, color: "#98c379" },
]);

export function stater(): LanguageSupport {
  return new LanguageSupport(staterLanguage, [syntaxHighlighting(extraStyle)]);
}
