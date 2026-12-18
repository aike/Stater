/** lcp の WebSocket 接続（protocol.md §3）。要求と応答を id で対応付け、切れたら再接続する。 */

export type Json = Record<string, any>;

export interface ClientHandlers {
  onOpen(): void;
  onClose(): void;
  onNotify(msg: Json): void;
  /** §11.3 のバイナリフレーム */
  onBinary?(data: ArrayBuffer): void;
}

/** 0.5 → 1 → 2 → 4 秒、以後 4 秒間隔（§3.1） */
const BACKOFF = [500, 1000, 2000, 4000];
const REQUEST_TIMEOUT = 10_000;

export class LcpClient {
  private ws: WebSocket | null = null;
  private nextId = 1;
  private waiting = new Map<number, { resolve: (m: Json) => void; reject: (e: Error) => void; timer: number }>();
  private attempt = 0;
  private stopped = false;

  constructor(
    private readonly url: string,
    private readonly handlers: ClientHandlers,
  ) {}

  get connected(): boolean {
    return this.ws?.readyState === WebSocket.OPEN;
  }

  start() {
    this.stopped = false;
    this.connect();
  }

  private connect() {
    if (this.stopped) return;
    const ws = new WebSocket(this.url);
    this.ws = ws;
    let opened = false;
    ws.onopen = () => {
      opened = true;
      this.attempt = 0;
      this.handlers.onOpen();
    };
    ws.binaryType = "arraybuffer";
    ws.onmessage = (e) => {
      if (e.data instanceof ArrayBuffer) {
        this.handlers.onBinary?.(e.data);
        return;
      }
      if (typeof e.data !== "string") return;
      let msg: Json;
      try {
        msg = JSON.parse(e.data);
      } catch {
        return;
      }
      if (msg.type === "result" && typeof msg.id === "number") {
        const w = this.waiting.get(msg.id);
        if (w) {
          this.waiting.delete(msg.id);
          clearTimeout(w.timer);
          w.resolve(msg);
        }
      } else {
        this.handlers.onNotify(msg);
      }
    };
    ws.onclose = () => {
      this.ws = null;
      for (const [, w] of this.waiting) {
        clearTimeout(w.timer);
        w.reject(new Error("disconnected"));
      }
      this.waiting.clear();
      if (opened) this.handlers.onClose();
      const delay = BACKOFF[Math.min(this.attempt, BACKOFF.length - 1)];
      this.attempt++;
      setTimeout(() => this.connect(), delay);
    };
    ws.onerror = () => {
      // onclose が続けて呼ばれる
    };
  }

  /** 要求を送り、応答（result）を待つ。ok:false でも resolve する */
  request(msg: Json): Promise<Json> {
    const ws = this.ws;
    if (!ws || ws.readyState !== WebSocket.OPEN) return Promise.reject(new Error("engine is not connected"));
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = window.setTimeout(() => {
        this.waiting.delete(id);
        reject(new Error(`no response to ${msg.type}`));
      }, REQUEST_TIMEOUT);
      this.waiting.set(id, { resolve, reject, timer });
      ws.send(JSON.stringify({ ...msg, id }));
    });
  }

  /** 通知（応答なし） */
  notify(msg: Json) {
    if (this.connected) this.ws!.send(JSON.stringify(msg));
  }
}
