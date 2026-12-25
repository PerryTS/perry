// Helper for language/module/dynamic-import-compiled-no-fallback.ts.
export const label = "compiled target";
export class Panel {
  readonly width: number;
  constructor(width: number) {
    this.width = width;
  }
  render(): string {
    return "[" + "-".repeat(this.width) + "]";
  }
}
