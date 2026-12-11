// The receiver's own and inherited `pop` change after construction, behind an
// `import type` annotation.
import type { Stack } from "./fixtures/type_only_stack.ts";
import { Stack as RealStack } from "./fixtures/type_only_stack.ts";

function pop(s: Stack): unknown {
  return s.pop();
}
function show(label: string, f: () => unknown): void {
  try {
    const v = f();
    console.log(label, v !== null && typeof v === "object" && "id" in v ? "id " + (v as Stack).id : v);
  } catch (e) {
    const { name, message } = e as Error;
    console.log(label, "threw", name, message.endsWith(" is not a function") ? "not a function" : message);
  }
}
const make = (): Stack => new RealStack(new RealStack(null, 1), 2);

const own = make();
(own as any).pop = () => "own pop";
show("own", () => pop(own));
delete (own as any).pop;
show("own deleted", () => pop(own));

const defined = make();
Object.defineProperty(defined, "pop", { get: () => () => "getter pop", configurable: true });
show("accessor", () => pop(defined));

const extra = make();
(extra as any).later = 1;
delete (extra as any).parent;
show("key deleted", () => pop(extra));

const frozen = Object.freeze(make());
show("frozen", () => pop(frozen));

const rebased = make();
Object.setPrototypeOf(rebased, { pop: () => "other prototype" });
show("setPrototypeOf", () => pop(rebased));
const bare = make();
Object.setPrototypeOf(bare, null);
show("null prototype", () => pop(bare));
const arrayish = make();
Object.setPrototypeOf(arrayish, Array.prototype);
show("Array.prototype", () => pop(arrayish));

const original = RealStack.prototype.pop;
RealStack.prototype.pop = function () {
  return "patched " + this.id;
} as any;
show("patched class", () => pop(make()));
delete (RealStack.prototype as any).pop;
show("deleted from class", () => pop(make()));
RealStack.prototype.pop = original;
show("restored", () => pop(make()));
