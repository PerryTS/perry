class UniformGroup {
    count = 3;
    get values(): number { return this.count; }
    update(n: number): number {
        let sum = 0;
        for (let i = 0; i < n; i++) sum += this.values;
        return sum;
    }
}
class Middle extends UniformGroup { m = 1; }
class First extends Middle { a = 1; }
class Second extends Middle { b = 2; }

const rounds = Number(process.argv[2] || 10);
console.log(new First().update(rounds), new Second().update(rounds));
