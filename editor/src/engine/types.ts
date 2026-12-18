/** エディタとサウンドエンジンの境界。エンジン差し替え時はこの実装を増やす。 */

export type LogLevel = "info" | "error";

export interface LogMessage {
  level: LogLevel;
  text: string;
}

export interface EvalError {
  message: string;
  /** 1 始まり。評価したコード文字列内の行番号 */
  line?: number;
}

/** 評価コード内のノブ。位置は評価コード文字列内のオフセット */
export interface ParamBinding {
  id: string;
  value: number;
  /** 数値リテラル先頭 */
  numFrom: number;
  /** 注釈コメント末尾 */
  to: number;
}

export type EvalResult = { ok: true } | { ok: false; error: EvalError };

export interface EngineAdapter {
  readonly name: string;
  /** "document": 常に全文評価 / "block": カーソル位置ブロック評価 */
  readonly evalScope: "block" | "document";
  init(): Promise<void>;
  evaluate(code: string, params: ParamBinding[]): Promise<EvalResult>;
  /** ノブ直送 */
  setParam(id: string, value: number): void;
  hush(): void;
  onLog(cb: (msg: LogMessage) => void): void;
}
