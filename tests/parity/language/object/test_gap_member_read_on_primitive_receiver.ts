// A member read on a primitive receiver is a read through the primitive's
// wrapper prototype: an absent key is undefined, never a TypeError.
// (PerryCode workbench: a WorkbenchPhase number reaches an editorTypeId test.)
interface IEditorContribution { editorTypeId: string; }
function isOn(obj: any): boolean { const candidate = obj; return !!candidate && typeof candidate.editorTypeId === "string"; }
function isOnU(obj: unknown): boolean { const candidate = obj as any; return !!candidate && typeof candidate.editorTypeId === "string"; }
function isOnI(obj: unknown): obj is IEditorContribution { const candidate = obj as IEditorContribution; return !!candidate && typeof candidate.editorTypeId === "string"; }
function readAny(obj: any): unknown { return obj.editorTypeId; }
class Registry {
  register(id: string, phase: number | { editorTypeId: string }): string {
    return id + ":" + isOn(phase) + "/" + isOnU(phase) + "/" + isOnI(phase);
  }
}
const vals: unknown[] = [3, 0.5, -0, 2147483648, "s", "", true, false, 10n, undefined, null, {}, { editorTypeId: "x" }, { editorTypeId: 1 }];
for (const v of vals) console.log(typeof v, isOn(v), isOnU(v), isOnI(v), String(readAny(v ?? {})));
const r = new Registry();
console.log(r.register("a", 3));
console.log(r.register("b", { editorTypeId: "e" }));
const n: any = 7;
console.log(n.foo, (true as any).bar, ("q" as any).baz, (10n as any).qux, n.toFixed(1), (true as any).toString());
