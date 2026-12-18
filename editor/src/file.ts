import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";

const FILTERS = [
  { name: "Stater", extensions: ["stater"] },
  { name: "Text", extensions: ["txt"] },
  { name: "All", extensions: ["*"] },
];

export const readFile = (path: string) => invoke<string>("read_text_file", { path });
export const writeFile = (path: string, contents: string) =>
  invoke<void>("write_text_file", { path, contents });
export const getLastFile = () => invoke<string | null>("get_last_file");
export const setLastFile = (path: string | null) => invoke<void>("set_last_file", { path });

export async function pickOpenPath(): Promise<string | null> {
  const p = await open({ multiple: false, directory: false, filters: FILTERS });
  return typeof p === "string" ? p : null;
}

export async function pickSavePath(current: string | null): Promise<string | null> {
  return save({ filters: FILTERS, defaultPath: current ?? "untitled.stater" });
}

export interface AutosaveFile {
  autosavePath: string;
  text: string;
  savedAt: number;
  newer: boolean;
}
/** 自動保存（`path` が null なら無題の文書） */
export const readAutosave = (path: string | null) => invoke<AutosaveFile | null>("read_autosave", { path });
export const writeAutosave = (path: string | null, contents: string) => invoke<void>("write_autosave", { path, contents });
export const removeAutosave = (path: string | null) => invoke<void>("remove_autosave", { path });

export const basename = (p: string) => p.split(/[\\/]/).pop() ?? p;
