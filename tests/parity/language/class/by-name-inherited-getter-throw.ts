class Base {
    reads = 0;
    get values() {
        this.reads++;
        if (this.reads === 2) throw new Error("second read");
        return this.reads;
    }
    read() { return this.values; }
}
class Leaf extends Base {}
const item = new Leaf();
console.log(item.read());
try {
    console.log(item.read());
} catch (error) {
    console.log((error as Error).message, item.reads);
}
console.log(item.read());
