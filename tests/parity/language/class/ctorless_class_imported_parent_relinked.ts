// The same classes after their parent changes: `new` follows the live parent.
import { Rest, Args } from "./fixtures/ctorless_parents.ts";
class A1 extends Rest { o = 1; make() { return new A1(1, 2); } }
class A2 extends A1 { p = 2; make() { return new A2(3, 4); } }
class B1 extends Args { o = 1; make() { return new (B1 as any)(1, 2); } }
class Other { other: any; constructor(...a: any[]) { this.other = a; } }
const show = () => console.log(JSON.stringify([new A1().make(), new A2().make(), new B1().make(), new A2(7, 8)]));
show();
Object.setPrototypeOf(A1, Other);
Object.setPrototypeOf(B1, Other);
show();
