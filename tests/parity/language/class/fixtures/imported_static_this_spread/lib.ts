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
}
