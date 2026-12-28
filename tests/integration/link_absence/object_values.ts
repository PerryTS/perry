// HWS hook: js_runtime_install_object_values
// HWS prefixes: js_object_alloc|js_object_get_field
class Point { constructor(public x: number, public y: number) {} toString() { return `${this.x},${this.y}`; } }
const points = [new Point(1, 2), new Point(3, 4)];
console.log(String(points[0]), points.length, { sum: points[1].x + points[1].y }.sum);
