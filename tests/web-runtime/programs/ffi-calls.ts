declare function host_count(...values: any[]): string;
declare function host_over(a: number, b: number): string;
declare function host_over(a: number): string;
declare function host_this(this: unknown, a: number): string;
declare function host_throws(kind: string): void;
declare function host_missing(): void;

console.log(host_count(), host_count(1, 2, 3));
console.log(host_over(1, 2), host_over(3));
console.log(host_this(4));
for (const kind of ["error", "type", "value"]) {
    try {
        host_throws(kind);
    } catch (e: any) {
        console.log(e instanceof TypeError, e instanceof Error, e.message ?? e);
    }
}
try {
    host_missing();
} catch (e: any) {
    console.log(e instanceof TypeError, e.message);
}
const list: any[] = [2, "three"];
console.log(host_count(...list), host_count(1, ...list, ...[], 4), host_count(...[]));
console.log(host_over(...[5, 6]), host_count(...[{ a: 1 }, null, true]));
console.log("after");
