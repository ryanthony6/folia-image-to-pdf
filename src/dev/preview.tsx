// Dev-only harness: renders the real App with Tauri's mock IPC standing in for Rust.
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import ReactDOM from "react-dom/client";

const SAMPLES: [string, number, number, string][] = [
  ["receipt-scan.jpg", 1240, 1754, "#e9e4d8"],
  ["whiteboard.jpg", 4032, 3024, "#cfd8dc"],
  ["page-2.png", 2480, 3508, "#f4f4f4"],
  ["family-photo.jpg", 3024, 4032, "#8aa399"],
  ["IMG_2041.HEIC", 0, 0, ""],
  ["diagram.webp", 1600, 900, "#b7c9e2"],
];

function thumb(w: number, h: number, bg: string) {
  const s = 320 / Math.max(w, h);
  const c = document.createElement("canvas");
  c.width = Math.round(w * s);
  c.height = Math.round(h * s);
  const g = c.getContext("2d")!;
  g.fillStyle = bg;
  g.fillRect(0, 0, c.width, c.height);
  g.fillStyle = "rgba(30,42,36,.35)";
  for (let y = 24; y < c.height - 20; y += 18) g.fillRect(20, y, c.width * (0.5 + ((y * 7) % 40) / 100), 6);
  return c.toDataURL("image/jpeg");
}

mockWindows("main");
mockIPC(
  async (cmd, args: any) => {
    if (cmd === "plugin:dialog|open") return args.options.directory ? "C:\\Users\\me\\Documents" : SAMPLES.map(([n]) => `C:\\Users\\me\\Pictures\\${n}`);
    if (cmd === "plugin:dialog|save") return "C:\\Users\\me\\Documents\\Images.pdf";
    if (cmd === "inspect_images") {
      for (const path of args.paths as string[]) {
        await new Promise((r) => setTimeout(r, 150));
        const name = path.split("\\").pop()!;
        const [, w, h, bg] = SAMPLES.find(([n]) => n === name)!;
        args.onItem.onmessage(
          w
            ? { path, name, format: name.split(".").pop()!.toUpperCase().replace("JPG", "JPEG"), width: w, height: h, bytes: w * h * 0.4, thumb: thumb(w, h, bg), error: null }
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
