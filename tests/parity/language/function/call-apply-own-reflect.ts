// fn.apply = Reflect.apply: an own key that holds another intrinsic named "apply".
function add(a: number, b: number) { return a + b; }
function f() { return "f"; }
(f as any).apply = Reflect.apply;
try { console.log((f as any).apply(add, null, [1, 2])); } catch (e: any) { console.log(e.constructor.name); }
const g: any = function () { return "g"; };
Object.defineProperty(g, "apply", { value: Reflect.apply });
try { console.log(g.apply(add, null, [3, 4])); } catch (e: any) { console.log(e.constructor.name); }
class S { static apply = Reflect.apply; }
try { console.log((S as any).apply(add, null, [5, 6])); } catch (e: any) { console.log(e.constructor.name); }
