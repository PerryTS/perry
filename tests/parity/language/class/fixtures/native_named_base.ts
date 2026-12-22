export default class Base {
  tag: string;
  constructor(tag = "none") { this.tag = tag; }
  who() { return "program " + this.tag; }
}
export class Transform extends Base {}
