/** 1 行実行フィールド（protocol.md §7.1）。⌘L でフォーカス、↑↓ で履歴、Esc でエディタに戻る。 */

const HISTORY_KEY = "lceditor.commandHistory";
const HISTORY_MAX = 100;

export interface CommandLineOptions {
  input: HTMLInputElement;
  /** 直前の結果を出す場所（✓ / ✗ と実行したコマンド） */
  result?: HTMLElement | null;
  /** 実行する。成功したら true */
  run: (text: string) => Promise<boolean>;
  /** エディタにフォーカスを戻す */
  back: () => void;
}

export function setupCommandLine(opts: CommandLineOptions) {
  const { input } = opts;
  let history: string[] = [];
  try {
    history = JSON.parse(localStorage.getItem(HISTORY_KEY) ?? "[]");
  } catch {
    history = [];
  }
  let index = history.length;
  let draft = "";

  const save = () => localStorage.setItem(HISTORY_KEY, JSON.stringify(history.slice(-HISTORY_MAX)));

  input.addEventListener("keydown", async (e) => {
    if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      const text = input.value.trim();
      if (!text) return;
      if (history[history.length - 1] !== text) history.push(text);
      if (history.length > HISTORY_MAX) history = history.slice(-HISTORY_MAX);
      save();
      index = history.length;
      draft = "";
      input.value = "";
      const bar = input.closest<HTMLElement>("#cmdline");
      bar?.classList.remove("ran-ok", "ran-failed");
      const ok = await opts.run(text);
      input.classList.toggle("failed", !ok);
      if (!ok) input.value = text; // 直せるように戻す
      if (bar) {
        void bar.offsetWidth; // アニメーションをやり直す
        bar.classList.add(ok ? "ran-ok" : "ran-failed");
      }
      if (opts.result) {
        opts.result.textContent = `${ok ? "✓" : "✗"} ${text}`;
        opts.result.classList.toggle("failed", !ok);
      }
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (index === history.length) draft = input.value;
      if (index > 0) index--;
      input.value = history[index] ?? draft;
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      if (index < history.length) index++;
      input.value = index === history.length ? draft : history[index];
    } else if (e.key === "Escape") {
      e.preventDefault();
      opts.back();
    }
  });
  input.addEventListener("input", () => input.classList.remove("failed"));

  return {
    focus() {
      input.focus();
      input.select();
    },
  };
}
