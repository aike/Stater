import { Menu, MenuItem, PredefinedMenuItem, Submenu } from "@tauri-apps/api/menu";

/**
 * アプリのメニュー（Tauri）。File に New・Open・Open Recent・Save・Save As・Close。
 * 標準のメニューを置き換えるので、コピーやペーストのために Edit も作る。
 */

export interface MenuActions {
  newFile(): void;
  open(): void;
  openRecent(path: string): void;
  clearRecent(): void;
  save(): void;
  saveAs(): void;
  closeWindow(): void;
  quit(): void;
}

// ---- 最近使ったファイル ----

const RECENT_KEY = "lceditor.recentFiles";
const RECENT_MAX = 10;

export function recentFiles(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
}

/** 先頭に足す（同じものは前から消す） */
export function addRecent(path: string): string[] {
  const list = [path, ...recentFiles().filter((p) => p !== path)].slice(0, RECENT_MAX);
  localStorage.setItem(RECENT_KEY, JSON.stringify(list));
  return list;
}

export function removeRecent(path: string): string[] {
  const list = recentFiles().filter((p) => p !== path);
  localStorage.setItem(RECENT_KEY, JSON.stringify(list));
  return list;
}

export function clearRecent(): string[] {
  localStorage.setItem(RECENT_KEY, "[]");
  return [];
}

/** メニューに出す名前：ファイル名 — フォルダ */
export function recentLabel(path: string): string {
  const parts = path.split(/[\\/]/);
  const name = parts.pop() ?? path;
  const dir = parts.join("/").replace(/^\/Users\/[^/]+/, "~");
  return dir ? `${name} — ${dir}` : name;
}

// ---- メニュー ----

/** メニューを作り、アプリのメニューにする（最近使ったファイルが変わったら呼び直す） */
export async function installMenu(actions: MenuActions, recent: string[]): Promise<void> {
  const item = (text: string, action: () => void, accelerator?: string, enabled = true) =>
    MenuItem.new({ text, action, accelerator, enabled });
  const sep = () => PredefinedMenuItem.new({ item: "Separator" });

  const recentItems = recent.length
    ? [...(await Promise.all(recent.map((p) => item(recentLabel(p), () => actions.openRecent(p))))), await sep()]
    : [];
  const openRecent = await Submenu.new({
    text: "Open Recent",
    items: [...recentItems, await item("Clear Menu", () => actions.clearRecent(), undefined, recent.length > 0)],
  });

  const app = await Submenu.new({
    text: "lceditor",
    items: [
      await PredefinedMenuItem.new({ item: { About: null } }),
      await sep(),
      await PredefinedMenuItem.new({ item: "Services" }),
      await sep(),
      await PredefinedMenuItem.new({ item: "Hide" }),
      await PredefinedMenuItem.new({ item: "HideOthers" }),
      await PredefinedMenuItem.new({ item: "ShowAll" }),
      await sep(),
      // 未保存の確認を通すため、標準の Quit は使わない
      await item("Quit lceditor", () => actions.quit(), "CmdOrCtrl+Q"),
    ],
  });
  const fileMenu = await Submenu.new({
    text: "File",
    items: [
      await item("New", () => actions.newFile(), "CmdOrCtrl+N"),
      await item("Open…", () => actions.open(), "CmdOrCtrl+O"),
      openRecent,
      await sep(),
      await item("Save", () => actions.save(), "CmdOrCtrl+S"),
      await item("Save As…", () => actions.saveAs(), "CmdOrCtrl+Shift+S"),
      await sep(),
      await item("Close Window", () => actions.closeWindow(), "CmdOrCtrl+W"),
    ],
  });
  const edit = await Submenu.new({
    text: "Edit",
    items: [
      await PredefinedMenuItem.new({ item: "Undo" }),
      await PredefinedMenuItem.new({ item: "Redo" }),
      await sep(),
      await PredefinedMenuItem.new({ item: "Cut" }),
      await PredefinedMenuItem.new({ item: "Copy" }),
      await PredefinedMenuItem.new({ item: "Paste" }),
      await PredefinedMenuItem.new({ item: "SelectAll" }),
    ],
  });
  const windowMenu = await Submenu.new({
    text: "Window",
    items: [
      await PredefinedMenuItem.new({ item: "Minimize" }),
      await PredefinedMenuItem.new({ item: "Zoom" }),
      await sep(),
      await PredefinedMenuItem.new({ item: "BringAllToFront" }),
    ],
  });
  const menu = await Menu.new({ items: [app, fileMenu, edit, windowMenu] });
  await menu.setAsAppMenu();
}
