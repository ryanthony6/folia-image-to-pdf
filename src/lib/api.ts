// Every call into the Rust backend lives here, typed to match src-tauri/src.
import { Channel, invoke } from "@tauri-apps/api/core";

export type ImageMeta = {
  path: string;
  name: string;
  format: string;
  width: number;
  height: number;
  bytes: number;
  thumb: string | null;
  error: string | null;
};

export type Orientation = "auto" | "portrait" | "landscape";
export type Quality = "original" | "high" | "medium" | "low";

export type ConvertOptions = {
  orientation: Orientation;
  marginMm: number;
  quality: Quality;
};

export type Output = { mode: "single"; path: string } | { mode: "perImage"; dir: string };

export type Progress = { done: number; total: number };
export type ConvertResult = { files: string[]; bytes: number };

/** Reads images in the background; `onItem` fires as each one is ready. */
export function inspectImages(paths: string[], onItem: (m: ImageMeta) => void) {
  const channel = new Channel<ImageMeta>();
  channel.onmessage = onItem;
  return invoke<void>("inspect_images", { paths, onItem: channel });
}

export function convertImages(
  paths: string[],
  output: Output,
  options: ConvertOptions,
  onProgress: (p: Progress) => void,
) {
  const channel = new Channel<Progress>();
  channel.onmessage = onProgress;
  return invoke<ConvertResult>("convert_images", { paths, output, options, onProgress: channel });
}

export function cancelConversion() {
  return invoke<void>("cancel_conversion");
}

export const IMAGE_EXTENSIONS = ["jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff", "gif", "heic", "heif"];

export function isImagePath(p: string) {
  const ext = p.split(".").pop()?.toLowerCase() ?? "";
  return IMAGE_EXTENSIONS.includes(ext);
}
