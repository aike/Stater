/**
 * キーの表示。表記は macOS の記号で書いておき、Mac 以外では Ctrl などの表記に直す。
 * Mac かどうかは、CodeMirror が Mod を ⌘ と Ctrl のどちらにするかと同じ判定。
 */

export const IS_MAC = typeof navigator !== "undefined" && /Mac/.test(navigator.platform);
export const IS_WINDOWS = typeof navigator !== "undefined" && /Win/.test(navigator.platform);

/** macOS の記号のキー表記（`⌘⇧↵`、`⌃⌘F`、`⌘+click` など）を、この OS の表記にする */
export function keyLabel(mac: string, isMac = IS_MAC): string {
  if (isMac) return mac;
  return mac
    .replace(/⌃⌘F/g, "F11") // フルスクリーンは Mac 以外では F11
    .replace(/⌘\+/g, "Ctrl+") // ⌘+click
    .replace(/⌘/g, "Ctrl+")
    .replace(/⇧/g, "Shift+")
    .replace(/↵/g, "Enter");
}
