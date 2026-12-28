interface Shape { side: number }
export default Shape;
export const area = (s: Shape) => s.side * s.side;
