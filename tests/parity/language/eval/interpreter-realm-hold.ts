function fromRealm(n: number) {
    return n + 1;
}

const math: any = Math;
math.readFromRealm = fromRealm;
const body = process.argv[2] || "return Math.readFromRealm(41)";
console.log(new Function(body)());
