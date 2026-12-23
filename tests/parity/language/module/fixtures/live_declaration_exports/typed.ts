export class TypedEv { tag: string = "ev"; who(): string { return this.tag; } }
export class TypedOt { tag: string = "ot"; n: number = 1; who(): string { return this.tag; } }
export function pick(): string { return "p"; }
export function swap(): void {
  // @ts-ignore
  TypedEv = TypedOt;
  // @ts-ignore
  pick = (): string => "p2";
}
