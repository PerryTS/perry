// R-TRIP-BOUND refuses the cap when the counter is written in the nest by
// anything but a literal step: each write below moves `x` past what the
// nest steps alone could reach, and the reads must see those values.
"use strict";
const u = new Uint8Array(256);
for (let i = 0; i < 256; i++) u[i] = (i * 7 + 3) & 255;
const arr = [];
for (let i = 0; i < 256; i++) arr.push(i * 11);

function destructure(a) {
  let s = 0;
  let x = 0;
  for (let i = 0; i < 4; i++) {
    s += (u[x++] ?? 1000) + (arr[x] ?? 2000);
    [x] = a;
  }
  return s + ":" + x;
}

function forOfExisting(a) {
  let s = 0;
  let x = 0;
  for (let i = 0; i < 3; i++) {
    s += u[x++] ?? 1000;
    for (x of a) s += arr[x] ?? 2000;
  }
  return s + ":" + x;
}

function forInExisting(o) {
  let s = 0;
  let x = 0;
  for (let i = 0; i < 3; i++) {
    s += u[x++] ?? 1000;
    for (x in o) s += (arr[x] ?? 2000) + x.length;
    x = +x + 100;
  }
  return s + ":" + x;
}

function logicalAssign() {
  let s = 0;
  let x = 0;
  for (let i = 0; i < 5; i++) {
    s += u[x] ?? 1000;
    x &&= x + 90;
    x ||= 1;
    x++;
  }
  return s + ":" + x;
}

function powAssign() {
  let s = 0;
  let x = 1;
  for (let i = 0; i < 4; i++) {
    s += (u[x] ?? 1000) + (arr[x] ?? 2000);
    x **= 2;
    x++;
  }
  return s + ":" + x;
}

function catchSameName() {
  let s = 0;
  let x = 0;
  for (let i = 0; i < 4; i++) {
    s += u[x++] ?? 1000;
    try {
      throw 200 + i;
    } catch (x) {
      s += arr[x] ?? 2000;
    }
    try {
      if (i & 1) throw 150;
    } catch (e) {
      x = e;
    }
  }
  return s + ":" + x;
}

function compoundOther() {
  let s = 0;
  let x = 0;
  for (let i = 0; i < 4; i++) {
    s += u[x++] ?? 1000;
    x *= 3;
    x -= -5;
    x <<= 1;
  }
  return s + ":" + x;
}

for (let r = 0; r < 2; r++) {
  console.log("destructure", destructure([120 + r]), destructure([300]));
  console.log("forOf", forOfExisting([40, 250 + r]), forOfExisting([]));
  console.log("forIn", forInExisting({ 7: 1, 130: 2 }), forInExisting({}));
  console.log("logical", logicalAssign());
  console.log("pow", powAssign());
  console.log("catch", catchSameName());
  console.log("compound", compoundOther());
}
