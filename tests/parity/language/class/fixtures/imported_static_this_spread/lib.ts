export class Resp {
  body: unknown;
  status: number;
  headers: object;
  constructor(body: unknown, status: number, headers: object) {
    this.body = body;
    this.status = status;
    this.headers = headers;
  }
  static get(status: number, headers: object, body: unknown): Resp {
    return new this(body, status, headers);
  }
  static make(status: number): Resp {
    return new this([], status, {});
  }
  static label = "Resp";
  static who(...args: number[]): string {
    return `${this.label}:${args.join()}`;
  }
  static shared: number[] = [];
  static get reader() {
    this.shared[0] = 2;
    return function (this: typeof Resp, value: number) { return `${this.label}:${value}`; };
  }
}
export class SubResp extends Resp {
  static label = "SubResp";
}
