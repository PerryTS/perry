// A program whose own classes and methods have the names of the fetch globals,
// and which uses none of the globals: perry links it without perry-stdlib.
import { FormData, Response } from "./fixtures/classes_named_like_fetch_globals.ts";

class Headers {
  names: string[] = [];
  set(name: string, value: string): void {
    this.names.push(`${name}:${value}`);
  }
  get size(): number {
    return this.names.length;
  }
}

const headers = new Headers();
headers.set("a", "1");
headers.set("b", "2");
console.log(headers.size, headers.names.join(), headers instanceof Headers);

const response = new Response("body", 404);
console.log(response.text(), response.status, response instanceof Response);
const json = Response.json({ a: [1, 2] });
console.log(json.text(), json instanceof Response, json.constructor === Response);
console.log(new FormData().append("k", "v").append("l", "w").parts);

class Request extends Response {
  override text(): string {
    return `request ${super.text()}`;
  }
}
console.log(new Request("r").text(), new Request("r") instanceof Response);

const net = {
  fetch(url: string): Response {
    return new Response(`offline ${url}`, 503);
  },
};
console.log(net.fetch("/scores").text());

class Client {
  fetch(url: string): string {
    return `client ${url}`;
  }
  twice(url: string): string {
    return `${this.fetch(url)} ${this.fetch(url)}`;
  }
}
console.log(new Client().twice("/x"));

function construct(File: new (name: string) => { name: string }): string {
  return new File("param").name;
}
console.log(
  construct(
    class {
      name: string;
      constructor(name: string) {
        this.name = name;
      }
    },
  ),
);

// A class that captures a local, constructed by a method of another class.
function scope(prefix: string): string[] {
  class Blob {
    label(): string {
      return `${prefix} blob`;
    }
  }
  class Store {
    make(): Blob {
      return new Blob();
    }
  }
  return [new Store().make().label(), new Blob().label()];
}
console.log(scope("first"), scope("second"));

// The same, with the constructing class first.
function forward(prefix: string): string {
  class Store {
    make(): Blob {
      return new Blob();
    }
  }
  class Blob {
    label(): string {
      return `${prefix} later`;
    }
  }
  return new Store().make().label();
}
console.log(forward("third"));
