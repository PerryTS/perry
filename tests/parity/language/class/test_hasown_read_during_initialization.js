// The fourth slot still holds a hole while its initializer reads the inherited method.
function read(receiver) { return receiver.hasOwnProperty; }
class Row {
    constructor() {
        this.a = 1;
        this.b = 2;
        this.c = 3;
        this.hasOwnProperty = typeof read(this);
    }
}
const row = new Row();
console.log(typeof read(row), read(row));
