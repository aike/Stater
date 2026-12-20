import { getCurrentWindow } from "@tauri-apps/api/window";

/**
 * 演奏向けの表示（editor.md §6）。
 * - 文字の大きさ（⌘= または ⌘+ / ⌘- / ⌘0）。次に起動したときも保つ
 * - フルスクリーン（Mac は ⌃⌘F、それ以外は F11）
 * - 演奏モード（⌘⇧F）：フルスクリーン、コンソールとステータスバーを隠す、文字を大きく、カーソル行を強調
 */

const DEFAULT_SIZE = 16;
const KEY = "lceditor.fontSize";
const PERFORM_BOOST = 6;

let fontSize = Number(localStorage.getItem(KEY)) || DEFAULT_SIZE;
let performing = false;

function apply() {
  const size = fontSize + (performing ? PERFORM_BOOST : 0);
  document.documentElement.style.setProperty("--font-size", `${size}px`);
}
apply();

export function changeFontSize(delta: number) {
  fontSize = Math.min(48, Math.max(9, fontSize + delta));
  localStorage.setItem(KEY, String(fontSize));
  apply();
}

export function resetFontSize() {
  fontSize = DEFAULT_SIZE;
  localStorage.removeItem(KEY);
  apply();
}

const win = () => {
  try {
    return getCurrentWindow();
  } catch {
    return null; // ブラウザで開いたとき（テスト）
  }
};

export async function toggleFullscreen() {
  const w = win();
  if (!w) return;
  await w.setFullscreen(!(await w.isFullscreen()));
}

export function isPerforming() {
  return performing;
}

export async function togglePerformMode(onChange?: (on: boolean) => void) {
  performing = !performing;
  document.body.classList.toggle("perform", performing);
  apply();
  onChange?.(performing);
  const w = win();
  if (w) await w.setFullscreen(performing).catch(() => {});
}
