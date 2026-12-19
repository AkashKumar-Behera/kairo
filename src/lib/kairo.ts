import { invoke, isTauri } from "@tauri-apps/api/core";

export type Mode = "standard" | "fast";

export interface Status {
  version: string;
  session: "off" | "starting" | "on";
  mode: Mode;
  brain_model: string;
  vision_model: string;
}

/** Status from the Rust side. In a plain browser (vite dev without Tauri) a fixed "off" status is shown instead. */
export async function getStatus(): Promise<Status> {
  if (!isTauri()) {
    return { version: "dev", session: "off", mode: "standard", brain_model: "gemini-helium-low", vision_model: "qwen3-vl:4b" };
  }
  return invoke<Status>("kairo_status");
}
