export class Response {
  status: number;
  body: string;
  constructor(body: string, status = 200) {
    this.body = body;
    this.status = status;
  }
  text(): string {
    return `own ${this.status} ${this.body}`;
  }
  static json(value: unknown): Response {
    return new Response(`json:${JSON.stringify(value)}`, 201);
  }
}

export class FormData {
  parts: string[] = [];
  append(name: string, value: string): this {
    this.parts.push(`${name}=${value}`);
    return this;
  }
}
