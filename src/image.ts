// Image tab: load a source and frame it for the icon and the background.
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { $, setStatus } from "./ui";

export type Target = "icon" | "background";

export interface ImageSettings {
  fit: string;
  crop: { x: number; y: number; width: number; height: number } | null;
  keepAlpha: boolean;
  colour: number[];
}

const SIZES: Record<Target, [number, number]> = { icon: [512, 512], background: [3840, 2160] };

class Editor {
  private root: HTMLElement;
  private canvas: HTMLCanvasElement;
  private fit: HTMLSelectElement;
  private zoom: HTMLInputElement;
  private colour: HTMLInputElement;
  private alpha: HTMLInputElement | null;
  private preview: ImageBitmap | null = null;
  private source = { width: 0, height: 0 };
  /** Crop centre as fractions of the source. */
  private centre = { x: 0.5, y: 0.5 };

  constructor(private target: Target) {
    this.root = $(`.editor[data-target="${target}"]`);
    this.canvas = $<HTMLCanvasElement>("canvas", this.root);
    this.fit = $<HTMLSelectElement>(".fit", this.root);
    this.zoom = $<HTMLInputElement>(".zoom", this.root);
    this.colour = $<HTMLInputElement>(".colour", this.root);
    this.alpha = this.root.querySelector<HTMLInputElement>(".alpha");
    for (const control of [this.fit, this.zoom, this.colour, this.alpha]) {
      control?.addEventListener("input", () => this.draw());
    }
    this.canvas.addEventListener("wheel", (e) => {
      if (this.fit.value !== "cover") return;
      e.preventDefault();
      this.zoom.value = String(Number(this.zoom.value) * (e.deltaY < 0 ? 1.08 : 1 / 1.08));
      this.draw();
    });
    this.canvas.addEventListener("pointerdown", (e) => this.canvas.setPointerCapture(e.pointerId));
    this.canvas.addEventListener("pointermove", (e) => {
      if (!this.canvas.hasPointerCapture(e.pointerId) || this.fit.value !== "cover") return;
      const crop = this.crop();
      const shown = this.canvas.getBoundingClientRect();
      this.centre.x -= (e.movementX / shown.width) * crop.width;
      this.centre.y -= (e.movementY / shown.height) * crop.height;
      this.draw();
    });
  }

  get loaded() {
    return this.preview !== null;
  }

  async show(width: number, height: number) {
    const png = await invoke<ArrayBuffer>("image_preview", { target: this.target });
    this.preview = await createImageBitmap(new Blob([png], { type: "image/png" }));
    this.source = { width, height };
    this.centre = { x: 0.5, y: 0.5 };
    this.zoom.value = "1";
    this.draw();
  }

  /** The framed region, as fractions of the source. Also keeps it in bounds. */
  private crop() {
    const [w, h] = SIZES[this.target];
    const aspect = w / h / (this.source.width / this.source.height);
    const zoom = Number(this.zoom.value);
    const width = Math.min(1, aspect) / zoom;
    const height = Math.min(1, 1 / aspect) / zoom;
    const clamp = (value: number, size: number) => Math.min(1 - size / 2, Math.max(size / 2, value));
    this.centre = { x: clamp(this.centre.x, width), y: clamp(this.centre.y, height) };
    return { x: this.centre.x - width / 2, y: this.centre.y - height / 2, width, height };
  }

  settings(): ImageSettings {
    const hex = this.colour.value;
    return {
      fit: this.fit.value,
      crop: this.fit.value === "cover" ? this.crop() : null,
      keepAlpha: this.alpha?.checked ?? false,
      colour: [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)),
    };
  }

  private draw() {
    const image = this.preview;
    if (!image) return;
    const context = this.canvas.getContext("2d")!;
    const { width: cw, height: ch } = this.canvas;
    const fit = this.fit.value;
    context.clearRect(0, 0, cw, ch);
    if (!this.alpha?.checked) {
      context.fillStyle = this.colour.value;
      context.fillRect(0, 0, cw, ch);
    }
    context.imageSmoothingQuality = "high";

    const place = (scale: number) => {
      const w = image.width * scale;
      const h = image.height * scale;
      context.drawImage(image, (cw - w) / 2, (ch - h) / 2, w, h);
    };
    let sourcePixels = this.source.width;
    if (fit === "cover") {
      const c = this.crop();
      context.drawImage(
        image,
        c.x * image.width, c.y * image.height, c.width * image.width, c.height * image.height,
        0, 0, cw, ch,
      );
      sourcePixels = c.width * this.source.width;
    } else if (fit === "contain") {
      context.filter = "blur(12px)";
      place(Math.max(cw / image.width, ch / image.height));
      context.filter = "none";
      place(Math.min(cw / image.width, ch / image.height));
    } else {
      context.drawImage(image, 0, 0, cw, ch);
    }

    this.canvas.classList.toggle("pannable", fit === "cover");
    $<HTMLElement>(".zoom-row", this.root).hidden = fit !== "cover";
    const [targetWidth, targetHeight] = SIZES[this.target];
    // "Contain" is limited by whichever side hits the target first.
    const upscaled =
      fit === "contain"
        ? this.source.width < targetWidth && this.source.height < targetHeight
        : sourcePixels < targetWidth - 1;
    $(".note", this.root).textContent =
      `Source ${this.source.width} × ${this.source.height}` +
      (upscaled ? ". It will be enlarged and may look soft." : ".") +
      (fit === "cover" ? " Drag to move, scroll to zoom." : "");
  }
}

export function setupImages(onLoaded: (target: Target) => void) {
  const editors: Record<Target, Editor> = { icon: new Editor("icon"), background: new Editor("background") };
  const url = $<HTMLInputElement>("#image-url");
  const status = $("#image-status");

  async function load(source: string) {
    const choice = $<HTMLSelectElement>("#image-target").value;
    const targets: Target[] = choice === "both" ? ["icon", "background"] : [choice as Target];
    setStatus(status, "Loading…");
    try {
      const info = await invoke<{ width: number; height: number }>("load_image", { source, targets });
      for (const target of targets) {
        await editors[target].show(info.width, info.height);
        onLoaded(target);
      }
      setStatus(status, "");
    } catch (error) {
      setStatus(status, String(error), true);
    }
  }

  $("#image-form").addEventListener("submit", (e) => {
    e.preventDefault();
    if (url.value.trim()) load(url.value.trim());
  });
  $("#image-browse").addEventListener("click", async () => {
    const path = await open({
      filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"] }],
    });
    if (path) load(path);
  });

  return { load, settings: (target: Target) => editors[target].settings() };
}
