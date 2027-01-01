// Local time hour by hour around each change of the offset, in zones whose
// changes fall at odd hours or are not one hour, read forward and backward.
const HOUR = 3_600_000;
const changes: [string, number[]][] = [
  ["Europe/Madrid", [Date.UTC(2026, 2, 29, 1), Date.UTC(2026, 9, 25, 1), Date.UTC(1940, 2, 16, 23)]],
  ["Australia/Lord_Howe", [Date.UTC(2026, 3, 4, 15), Date.UTC(2026, 9, 3, 15, 30)]],
  ["America/St_Johns", [Date.UTC(1988, 3, 3, 3, 31), Date.UTC(2026, 10, 1, 4, 30)]],
  ["Africa/Casablanca", [Date.UTC(2026, 1, 15, 2), Date.UTC(2026, 2, 22, 2)]],
  ["Pacific/Apia", [Date.UTC(2011, 11, 30, 10)]],
  ["Asia/Kolkata", [Date.UTC(1945, 9, 14, 17, 30)]],
];
for (const [zone, instants] of changes) {
  process.env.TZ = zone;
  for (const at of instants) {
    const forward: string[] = [];
    for (let h = -200; h <= 200; h++) {
      const d = new Date(at + h * HOUR);
      forward.push(`${d.getTimezoneOffset()}/${d.getFullYear()}-${d.getMonth()}-${d.getDate()}T${d.getHours()}:${d.getMinutes()}`);
    }
    const backward: string[] = [];
    for (let h = 200; h >= -200; h--) {
      const d = new Date(at + h * HOUR);
      backward.push(`${d.getTimezoneOffset()}/${d.getFullYear()}-${d.getMonth()}-${d.getDate()}T${d.getHours()}:${d.getMinutes()}`);
    }
    console.log(zone, new Date(at).toISOString(), forward.join() === backward.reverse().join());
    console.log(forward.filter((text, i) => i === 0 || text.split("/")[0] !== forward[i - 1].split("/")[0] || i % 50 === 0).join(" "));
    const wall = new Date(at);
    wall.setHours(wall.getHours() - 3);
    console.log(new Date(wall.getFullYear(), wall.getMonth(), wall.getDate(), 2, 30).getTime());
  }
}
