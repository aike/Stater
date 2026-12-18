import type { EngineAdapter, EvalResult, LogMessage } from "./types";

/**
 * 暫定アダプタ: ⌘↵ = ファイル保存。別途起動した stater エンジンがファイル監視でホットリロードする。
 *   cargo run --release -- <file.stater>
 * エラー表示・停止・ノブ直送は docs/protocol.md の実装（WebSocket アダプタ）で置き換える。
 */
export class StaterFileAdapter implements EngineAdapter {
  readonly name = "stater (file reload)";
  readonly evalScope = "document" as const;

  private logListeners: ((m: LogMessage) => void)[] = [];

  /** @param save 文書を保存し、保存先パスを返す（キャンセル時は null） */
  constructor(private readonly save: () => Promise<string | null>) {}

  async init(): Promise<void> {}

  async evaluate(): Promise<EvalResult> {
    const path = await this.save();
    if (!path) return { ok: false, error: { message: "保存がキャンセルされました" } };
    this.emit({ level: "info", text: "stater がホットリロードします（エラーはエンジンのターミナルに出力されます）" });
    return { ok: true };
  }

  setParam(): void {
    // 直送は未対応。ノブで書き換えた値は次の ⌘↵（保存）で反映される
  }

  hush(): void {
    this.emit({ level: "error", text: "停止は未対応です（プロトコル実装後に対応）。エンジンのターミナルで Ctrl+C してください" });
  }

  onLog(cb: (msg: LogMessage) => void): void {
    this.logListeners.push(cb);
  }

  private emit(msg: LogMessage) {
    for (const cb of this.logListeners) cb(msg);
  }
}
