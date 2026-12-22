/**
 * Latest-frame-wins JPEG renderer with generation invalidation.
 * Preserves PR #2's frame coalescing and stale-bitmap cleanup semantics:
 * incoming frames overwrite `pendingFrame` while `createImageBitmap` is in flight,
 * so decode/render never backpressures the WebView IPC channel.
 */
export class PreviewRenderer {
  private canvas: HTMLCanvasElement | null = null;
  private ctx: CanvasRenderingContext2D | null = null;
  private pendingFrame: Uint8Array | null = null;
  private lastBuffer: Uint8Array | null = null;
  private decoding = false;
  private generation = 0;
  private hasFrames = false;
  private lastDeviceId: string | null = null;
  private onChange: (info: { hasFrames: boolean; width: number; height: number }) => void;

  constructor(onChange: (info: { hasFrames: boolean; width: number; height: number }) => void) {
    this.onChange = onChange;
  }

  attach(canvas: HTMLCanvasElement | null) {
    this.canvas = canvas;
    this.ctx = canvas?.getContext("2d", { alpha: false }) ?? null;
    if (canvas && this.lastBuffer && this.lastDeviceId && !this.hasFrames) {
      this.pendingFrame = this.lastBuffer;
      if (!this.decoding) {
        this.decoding = true;
        void this.drain();
      }
    }
  }

  syncDevice(activeDeviceId: string | null, hasActiveDevice: boolean) {
    if (this.lastDeviceId && this.lastDeviceId !== activeDeviceId) {
      this.clear();
    }
    if (!hasActiveDevice && (this.hasFrames || this.lastBuffer)) {
      this.clear();
    }
    this.lastDeviceId = activeDeviceId;
  }

  push(buffer: Uint8Array) {
    if (!this.lastDeviceId) return;
    this.lastBuffer = buffer;
    this.pendingFrame = buffer;
    if (this.decoding) return;
    this.decoding = true;
    void this.drain();
  }

  private async drain() {
    try {
      while (this.pendingFrame) {
        const generation = this.generation;
        const current = this.pendingFrame;
        this.pendingFrame = null;
        const canvas = this.canvas;
        if (!canvas) continue;
        const part =
          current.buffer instanceof ArrayBuffer &&
          current.byteOffset === 0 &&
          current.byteLength === current.buffer.byteLength
            ? current.buffer
            : current.slice().buffer;
        const blob = new Blob([part], { type: "image/jpeg" });
        let bitmap: ImageBitmap | null = null;
        try {
          bitmap = await createImageBitmap(blob);
          if (generation !== this.generation || this.canvas !== canvas) continue;
          const widthChanged =
            canvas.width !== bitmap.width || canvas.height !== bitmap.height;
          if (widthChanged) {
            canvas.width = bitmap.width;
            canvas.height = bitmap.height;
          }
          this.ctx?.drawImage(bitmap, 0, 0);
          if (!this.hasFrames || widthChanged) {
            canvas.setAttribute(
              "aria-label",
              `Phone preview ${bitmap.width} × ${bitmap.height}`,
            );
            this.hasFrames = true;
            this.onChange({ hasFrames: true, width: bitmap.width, height: bitmap.height });
          }
        } catch (err) {
          console.warn("frame decode failed", err);
        } finally {
          bitmap?.close();
        }
      }
    } finally {
      this.decoding = false;
    }
  }

  clear() {
    this.generation += 1;
    this.pendingFrame = null;
    this.lastBuffer = null;
    if (this.canvas) {
      this.canvas.removeAttribute("aria-label");
      this.ctx?.clearRect(0, 0, this.canvas.width, this.canvas.height);
    }
    if (this.hasFrames) {
      this.hasFrames = false;
      this.onChange({ hasFrames: false, width: 480, height: 1056 });
    }
  }

  destroy() {
    this.clear();
    this.canvas = null;
    this.ctx = null;
  }
}
