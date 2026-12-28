// `board` is born dense with 16 elements and `q < 16` narrows `q`. The write
// `q += 20` is in the then branch of an inner `if` with an else branch, inside
// the then branch of an outer `if`, and the read after both sees it. Under
// PERRY_FACTS_SABOTAGE=narrowelse the join after an `if` keeps only the last
// arm's narrowing state, so the facts claim the key is the guard's [3, 15],
// in the floor, and the call loads the slot with no bound. The element
// tier's witness must report the false proof at the key.
class Board {
  board: number[] = new Array(16).fill(1);
  ep: number = process.argv.length > 100 ? 3 : 5;
  far: boolean = process.argv.length < 100;
  at(sq: number): number {
    return this.board[sq] ?? 0;
  }
  walk(): number {
    let q = this.ep;
    let n = 0;
    if (q < 16) {
      if (this.far) {
        if (this.ep > 0) { q += 20; } else { n += 1; }
      } else {
        n += 2;
      }
      return this.at(q) + n;
    }
    return -1;
  }
}
const b = new Board();
let s = 0;
for (let i = 0; i < 3; i++) s += b.walk() + 1;
console.log(s);
