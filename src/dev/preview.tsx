// Dev-only harness: renders the real App with Tauri's mock IPC standing in for Rust.
// Open /preview.html?demo to load the sample pages straight away (used for screenshots).
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import ReactDOM from "react-dom/client";

type Kind = "document" | "receipt" | "landscape" | "portrait" | "whiteboard" | "unsupported";
const SAMPLES: [string, number, number, Kind][] = [
  ["contract-page-1.jpg", 2480, 3508, "document"],
  ["contract-page-2.jpg", 2480, 3508, "document"],
  ["receipt.jpg", 1240, 2600, "receipt"],
  ["lake-trip.jpg", 4032, 3024, "landscape"],
  ["whiteboard.png", 3264, 2448, "whiteboard"],
  ["garden.jpg", 3024, 4032, "portrait"],
  ["IMG_2041.HEIC", 0, 0, "unsupported"],
];
const demo = new URLSearchParams(location.search).has("demo");
const samples = demo ? SAMPLES.filter(([, , , k]) => k !== "unsupported") : SAMPLES;
const FORMAT: Record<string, string> = { jpg: "JPEG", png: "PNG", webp: "WebP" };

function textLines(g: CanvasRenderingContext2D, x: number, y: number, w: number, bottom: number, step: number, seed: number) {
  g.fillStyle = "#9aa3a0";
  for (let i = 0; y < bottom; y += step, i++) {
    const len = i % 6 === 5 ? 0.45 : 0.82 + (((i + seed) * 37) % 17) / 100;
    g.fillRect(x, y, w * Math.min(len, 1), step * 0.38);
  }
}

function thumb(w: number, h: number, kind: Kind, seed: number) {
  const s = 320 / Math.max(w, h);
  const c = document.createElement("canvas");
  const W = (c.width = Math.round(w * s));
  const H = (c.height = Math.round(h * s));
  const g = c.getContext("2d")!;
  if (kind === "document") {
    g.fillStyle = "#fbfbf9";
    g.fillRect(0, 0, W, H);
    g.fillStyle = "#33403a";
    g.fillRect(W * 0.12, H * 0.08, W * 0.5, H * 0.025);
    textLines(g, W * 0.12, H * 0.15, W * 0.76, H * 0.86, H * 0.026, seed);
  } else if (kind === "receipt") {
    g.fillStyle = "#d9d4c7";
    g.fillRect(0, 0, W, H);
    g.fillStyle = "#f7f3e8";
    g.fillRect(W * 0.08, H * 0.02, W * 0.84, H * 0.96);
    g.fillStyle = "#4a4a44";
    g.fillRect(W * 0.3, H * 0.06, W * 0.4, H * 0.02);
    textLines(g, W * 0.16, H * 0.13, W * 0.68, H * 0.8, H * 0.03, seed);
    g.fillStyle = "#4a4a44";
    g.fillRect(W * 0.16, H * 0.84, W * 0.68, H * 0.015);
  } else if (kind === "whiteboard") {
    g.fillStyle = "#eef0ee";
    g.fillRect(0, 0, W, H);
    g.lineWidth = 3;
    g.lineCap = "round";
    const strokes: [string, number[]][] = [
      ["#2457c5", [0.1, 0.2, 0.35, 0.18]],
      ["#2457c5", [0.1, 0.3, 0.3, 0.3]],
      ["#c53a2f", [0.5, 0.25, 0.85, 0.25]],
      ["#1f7a4d", [0.15, 0.6, 0.4, 0.75]],
      ["#1f7a4d", [0.4, 0.75, 0.75, 0.55]],
    ];
    for (const [color, [x1, y1, x2, y2]] of strokes) {
      g.strokeStyle = color;
      g.beginPath();
      g.moveTo(x1 * W, y1 * H);
      g.lineTo(x2 * W, y2 * H);
      g.stroke();
    }
    g.strokeStyle = "#c53a2f";
    g.strokeRect(W * 0.55, H * 0.45, W * 0.3, H * 0.3);
  } else {
    // Photo: sky, sun, two hills, water or grass.
    const sky = g.createLinearGradient(0, 0, 0, H);
    sky.addColorStop(0, kind === "landscape" ? "#7fb2d9" : "#f2c48d");
    sky.addColorStop(0.6, kind === "landscape" ? "#cfe3ef" : "#f6e1bf");
    g.fillStyle = sky;
    g.fillRect(0, 0, W, H);
    g.fillStyle = kind === "landscape" ? "#fff6d8" : "#fbf3e2";
    g.beginPath();
    g.arc(W * 0.72, H * 0.28, Math.min(W, H) * 0.09, 0, Math.PI * 2);
    g.fill();
    g.fillStyle = "#5f7f6a";
    g.beginPath();
    g.moveTo(0, H * 0.62);
    g.quadraticCurveTo(W * 0.3, H * 0.38, W * 0.62, H * 0.62);
    g.fill();
    g.fillStyle = "#47664f";
    g.beginPath();
    g.moveTo(W * 0.35, H * 0.66);
    g.quadraticCurveTo(W * 0.7, H * 0.42, W, H * 0.6);
    g.lineTo(W, H * 0.7);
    g.fill();
    g.fillStyle = kind === "landscape" ? "#4f86ad" : "#6e9a5c";
    g.fillRect(0, H * 0.64, W, H * 0.36);
  }
  return c.toDataURL("image/jpeg", 0.9);
}

mockWindows("main");
mockIPC(
  async (cmd, args: any) => {
    if (cmd === "plugin:dialog|open") return args.options.directory ? "C:\\Users\\me\\Documents" : samples.map(([n]) => `C:\\Users\\me\\Pictures\\${n}`);
    if (cmd === "plugin:dialog|save") return "C:\\Users\\me\\Documents\\Images.pdf";
    if (cmd === "inspect_images") {
      for (const path of args.paths as string[]) {
        await new Promise((r) => setTimeout(r, demo ? 0 : 150));
        const name = path.split("\\").pop()!;
        const i = SAMPLES.findIndex(([n]) => n === name);
        const [, w, h, kind] = SAMPLES[i];
        args.onItem.onmessage(
          kind !== "unsupported"
            ? { path, name, format: FORMAT[name.split(".").pop()!], width: w, height: h, bytes: Math.round(w * h * 0.35), thumb: thumb(w, h, kind, i), error: null }
            : { path, name, format: "", width: 0, height: 0, bytes: 2_100_000, thumb: null, error: "HEIC/AVIF photos aren't supported yet. Export them as JPEG first." },
        );
      }
      return;
    }
    if (cmd === "convert_images") {
      const total = args.paths.length;
      for (let done = 0; done <= total; done++) {
        args.onProgress.onmessage({ done, total });
        await new Promise((r) => setTimeout(r, 400));
      }
      return { files: ["C:\\Users\\me\\Documents\\Images.pdf"], bytes: 8_400_000 };
    }
  },
  { shouldMockEvents: true },
);

const { default: App } = await import("../App");
ReactDOM.createRoot(document.getElementById("root")!).render(<App />);
if (demo) setTimeout(() => document.querySelector<HTMLButtonElement>(".empty .btn--primary")?.click(), 50);
