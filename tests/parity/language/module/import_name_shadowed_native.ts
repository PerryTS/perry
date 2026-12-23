// A declaration nearer than an import of the same name is the one a reference
// reads, and the import is the binding again after that scope (issue 17725).
import { EventEmitter } from "node:events";
import { Readable } from "node:stream";
import { StringDecoder } from "node:string_decoder";
import { basename } from "node:path";
import * as path from "node:path";
import * as util from "node:util";
import { Buffer } from "node:buffer";

const keys = (v: any) => JSON.stringify(Object.keys(v));
const importIsBack = (where: string) => {
  const e: any = new EventEmitter();
  class Sub extends EventEmitter {}
  console.log("after", where, typeof e.on, e instanceof EventEmitter, typeof new Sub().emit, basename("/a/b"));
};
class Arg {
  arg = 1;
  static st() {
    return "st";
  }
}

{
  const early = () => typeof EventEmitter + keys(new EventEmitter());
  class EventEmitter {
    inner = true;
    static make() {
      return "static";
    }
    on() {
      return "my on";
    }
  }
  const v: any = new EventEmitter();
  console.log("class", keys(new EventEmitter()), v.on(), typeof v.emit, v instanceof EventEmitter);
  console.log(EventEmitter.make(), typeof EventEmitter, keys({ EventEmitter }), early());
  console.log(new ({ EventEmitter }).EventEmitter() instanceof EventEmitter);
  class Sub extends EventEmitter {
    s = 1;
  }
  console.log("extends", keys(new Sub()), new Sub() instanceof EventEmitter, new Sub().on());
}
console.log(typeof new EventEmitter().on, basename("/a/b"), path.join("a", "b"), util.inspect(1));
importIsBack("class");

{
  class Readable {
    r = 1;
    static from(x: any) {
      return "mine" + x;
    }
  }
  class StringDecoder {
    d = 1;
  }
  class Buffer {
    static from() {
      return "my buffer";
    }
  }
  class path {
    static sep = "my sep";
    static join() {
      return "my join";
    }
  }
  class util {
    static inspect() {
      return "my inspect";
    }
  }
  console.log(keys(new Readable()), Readable.from(1), keys(new StringDecoder()), Buffer.from());
  console.log(path.sep, path.join(), util.inspect());
}
console.log(typeof Readable.from, typeof new StringDecoder("utf8").write, Buffer.from("ab").length);
console.log(path.sep, path.join("a", "b"), util.inspect([1]));

function inFunction() {
  class EventEmitter {
    fn = 1;
  }
  const outer = keys(new EventEmitter());
  {
    class EventEmitter {
      nested = 1;
    }
    console.log("nested", keys(new EventEmitter()));
  }
  return outer + keys(new EventEmitter());
}
console.log("function body", inFunction());
console.log(typeof new EventEmitter().on, basename("/a/b"), path.join("a", "b"), util.inspect(1));
importIsBack("function body");

{
  function basename(p: string) {
    return "my " + p;
  }
  function EventEmitter(this: any) {
    this.f = 1;
  }
  const r = basename("/a/b");
  console.log("function", r, basename("/a/b"), keys(new (EventEmitter as any)()));
}
console.log(typeof new EventEmitter().on, basename("/a/b"), path.join("a", "b"), util.inspect(1));
importIsBack("function");

{
  const EventEmitter = class {
    ce = 1;
    static z() {
      return "z";
    }
  };
  console.log("class expression", keys(new EventEmitter()), EventEmitter.z(), new EventEmitter() instanceof EventEmitter);
  class Sub extends EventEmitter {
    s = 1;
  }
  console.log(keys(new Sub()));
}
console.log(typeof new EventEmitter().on, basename("/a/b"), path.join("a", "b"), util.inspect(1));
importIsBack("class expression");

const named = class EventEmitter {
  ne = 1;
  static mk() {
    return new EventEmitter();
  }
};
console.log("named class expression", keys(named.mk()), named.mk() instanceof named);
console.log(typeof new EventEmitter().on, basename("/a/b"), path.join("a", "b"), util.inspect(1));
importIsBack("named class expression");

function parameter(EventEmitter: any, util: any) {
  const x = new EventEmitter();
  class Sub extends EventEmitter {}
  return keys(x) + (x instanceof EventEmitter) + EventEmitter.st() + keys(new Sub()) + util.inspect();
}
const mine = { inspect: () => "arg inspect", join: () => "arg join" };
console.log("parameter", parameter(Arg, mine));
console.log(((EventEmitter: any, path: any) => keys(new EventEmitter()) + EventEmitter.st() + path.join())(Arg, mine));
console.log({ m: (path: any) => path.join(), n(util: any) { return util.inspect(); } }.n(mine));
console.log(typeof new EventEmitter().on, basename("/a/b"), path.join("a", "b"), util.inspect(1));
importIsBack("parameter");

try {
  throw Arg;
} catch (EventEmitter: any) {
  class Sub extends EventEmitter {}
  const c = new EventEmitter();
  console.log("catch", keys(c), c instanceof EventEmitter, EventEmitter.st(), keys(new Sub()));
}
try {
  throw mine;
} catch (util: any) {
  console.log("catch", util.inspect());
}
console.log(typeof new EventEmitter().on, basename("/a/b"), path.join("a", "b"), util.inspect(1));
importIsBack("catch");

for (const EventEmitter of [Arg]) console.log("for of", keys(new EventEmitter()), EventEmitter.st());
switch (1 as number) {
  case 1:
    class EventEmitter {
      sw = 1;
    }
    console.log("switch", keys(new EventEmitter()));
}
console.log(typeof new EventEmitter().on, basename("/a/b"), path.join("a", "b"), util.inspect(1));
importIsBack("switch");
