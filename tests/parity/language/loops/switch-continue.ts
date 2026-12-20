// A switch can catch break, but continue still targets the nearest loop.
let plain = 0;
for (let i = 0; i < 5; i++) {
    switch (i) {
        case 1: continue;
        case 3: plain += 10; break;
    }
    plain += i;
}
console.log("plain", plain);

// Removing the inner loop used to silently redirect continue to the outer one.
let nested = 0;
for (let j = 0; j < 50; j++) {
    for (let i = 0; i < 5; i++) {
        switch (i) {
            case 1: continue;
            case 3: nested += 10; break;
        }
        nested += i;
    }
}
console.log("constant", nested);

function variable(count: number): number {
    let sum = 0;
    for (let j = 0; j < count; j++) {
        for (let i = 0; i < 4; i++) {
            switch (i) {
                case 0:
                    sum += 10;
                    // Fall through to the conditional continue.
                case 1:
                    if (j === 1) continue;
                    break;
                case 2:
                    break;
                default:
                    continue;
            }
            sum += i + 1;
        }
        sum += 100;
    }
    return sum;
}
console.log("variable", variable(3));

let w = 0;
let total = 0;
while (w < 4) {
    w++;
    switch (w) {
        case 2: continue;
    }
    total += w;
}
console.log("while", total);

let d = 0;
total = 0;
do {
    d++;
    switch (d) {
        case 1: break;
        default: continue;
    }
    total += d;
} while (d < 4);
console.log("do-while", total);

total = 0;
for (const value of [1, 2, 3, 4]) {
    switch (value) {
        case 3: continue;
    }
    total += value;
}
console.log("for-of", total);
