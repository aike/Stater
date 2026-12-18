/**
 * 自動保存（editor.md §6）。変更があれば数秒ごとに退避ファイルへ書く。
 * 保存したら退避ファイルを消す。起動時やファイルを開いたときに、残っていれば復元を提案する。
 * I/O は外から渡す（テストで差し替えられるように）。
 */

export interface AutosaveIO {
  write(path: string | null, text: string): Promise<void>;
  remove(path: string | null): Promise<void>;
}

export class Autosaver {
  private pending: string | null = null;
  private lastWritten: string | null = null;
  private path: string | null = null;
  private timer: ReturnType<typeof setInterval> | undefined;
  private busy = false;

  private readonly io: AutosaveIO;
  private readonly onError: (e: unknown) => void;

  constructor(io: AutosaveIO, onError: (e: unknown) => void = () => {}) {
    this.io = io;
    this.onError = onError;
  }

  /** 一定間隔で書き出しを始める */
  start(intervalMs = 3000) {
    clearInterval(this.timer);
    this.timer = setInterval(() => void this.flush(), intervalMs);
  }

  stop() {
    clearInterval(this.timer);
  }

  /** 開いているファイル（無題は null）が変わった。前のファイルの書きかけは捨てる */
  setPath(path: string | null) {
    this.path = path;
    this.pending = null;
    this.lastWritten = null;
  }

  /** 未保存の変更がある（`text` は今の全文） */
  changed(text: string) {
    this.pending = text;
  }

  /** 保存した、または変更を破棄した：退避ファイルを消す */
  async clear(path: string | null = this.path) {
    this.pending = null;
    this.lastWritten = null;
    try {
      await this.io.remove(path);
    } catch (e) {
      this.onError(e);
    }
  }

  /** 書くべきものがあれば書く */
  async flush() {
    const text = this.pending;
    if (text === null || text === this.lastWritten || this.busy) return;
    this.busy = true;
    const path = this.path;
    try {
      await this.io.write(path, text);
      // 書いている間にファイルが切り替わっていなければ、書いた内容を覚える
      if (path === this.path) this.lastWritten = text;
    } catch (e) {
      this.onError(e);
    } finally {
      this.busy = false;
    }
  }
}

/** 退避ファイルの中身を復元すべきか（元のファイルより新しく、中身が違う） */
export function shouldOfferRecovery(original: string | null, saved: { text: string; newer: boolean } | null): boolean {
  if (!saved || !saved.newer) return false;
  return saved.text !== (original ?? "");
}
