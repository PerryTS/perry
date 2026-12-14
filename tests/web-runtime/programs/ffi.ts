declare function bloom_init_window(width: number, height: number, title: string, fullscreen: boolean): void;
declare function bloom_draw_rect(x: number, y: number, w: number, h: number,
    r: number, g: number, b: number, a: number): void;
declare function bloom_echo(value: any): any;
declare function bloom_make_sound(): any;
declare function bloom_play(sound: any): string;
declare function bloom_missing(): any;

bloom_init_window(800, 600, "a long window title: ñ ✓", true);
bloom_draw_rect(0, 1.5, -2, 100, 1.0, 0.0, 0.0, NaN);
for (const value of [1, 2.5, -0, "", "ab", "a longer string ✓", true, false, null, undefined]) {
    const back = bloom_echo(value);
    console.log(typeof back, back === value, String(back));
}
bloom_echo([1, "two", { three: 3 }]);
const sound = bloom_make_sound();
console.log(typeof sound, bloom_play(sound));
bloom_missing();
