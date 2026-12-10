// Typed accessor sites on a class whose constructor runs code between its
// stores: `declare` fields create nothing at birth, so the getter can be read
// while the key it returns is still missing. The direct accessor call must
// serve the finished instance and the half-built one alike.

class Repo {
  hits = 0;
}

const seen: string[] = [];
let half: any;

function readRepo(g: Grammar): Repo {
  return g.provider;
}
function makeRepo(g: Grammar): Repo {
  half = g;
  seen.push("during " + String(readRepo(g)) + " " + Object.keys(g).join(","));
  return new Repo();
}

class Grammar {
  declare name: string;
  declare repo: Repo;
  declare rootId: number;
  constructor(name: string) {
    this.name = name;
    this.repo = makeRepo(this);
    this.rootId = -1;
  }
  get provider(): Repo { return this.repo; }
  set provider(v: Repo) { this.repo = v; }
}

// Writes through the setter before the constructor stores the key itself.
class Early extends Grammar {
  declare late: number;
  constructor() {
    super("early");
    this.late = 1;
  }
  get provider(): Repo { return super.provider; }
  set provider(v: Repo) { v.hits += 10; super.provider = v; }
}

const holders: any[] = [JSON.parse('{"provider":{"hits":5}}'), new Grammar("g"), new Early()];
for (const h of holders) {
  let total = 0;
  for (let i = 0; i < 100; i++) total += ++readRepo(h as Grammar).hits;
  const g = h as Grammar;
  g.provider = new Repo();
  console.log(total, readRepo(g).hits, Object.keys(g).join(","));
}
console.log(seen.join(" | "), half === holders[2]);

const frozen = new Grammar("f");
Object.freeze(frozen);
let threw = false;
try { frozen.provider = new Repo(); } catch (e) { threw = e instanceof TypeError; }
console.log("frozen", threw, readRepo(frozen).hits);

const removed: any = new Grammar("d");
delete removed.repo;
console.log("deleted", String(readRepo(removed)), Object.keys(removed).join(","));

const shadowed: any = new Grammar("s");
Object.defineProperty(shadowed, "provider", { value: { hits: 42 } });
console.log("own", readRepo(shadowed).hits);
