// Helper for test_gap_dynamic_import_compiled_no_fallback.ts.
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
