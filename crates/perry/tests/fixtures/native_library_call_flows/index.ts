export declare function bytes(n: number): Uint8Array;
export declare function echo(v: any): any;
export declare function second(a: any, b: any): any;
export declare function call(f: (x: number) => number, v: number): number;
export declare function word(f: () => string): number;
export declare function later(f: (x: number) => number): void;
export declare function fire(v: number): number;
export declare function poke(ta: Uint8Array, i: number, v: number): void;
export declare function set(o: object, k: string, v: any): void;
export declare function num(): number;
export declare function js_natfix_num(): number;
export declare function js_natfix_firen(v: number): number;

export declare function readJson(value: any): string;
export declare function done(value: number): Promise<number>;
