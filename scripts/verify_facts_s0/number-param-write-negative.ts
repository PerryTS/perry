// A parameter the body writes is a Number binding only while every argument
// and every write is a Number. `tag`'s parameter also takes a String from
// one of its own writes, so it is no such binding. Under
// PERRY_FACTS_SABOTAGE=numinput the facts claim every binding that may hold a
// Number: the witness at that store must report the String.
function tag(v: any, n: number): any {
  for (let i = 0; i < n; i++) {
    if (i === 2) v = "n" + v;
    else v++;
  }
  return v;
}
console.log(tag(1, 2), tag(1, 4));
