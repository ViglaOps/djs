// performance (0324): the shape scripts that time their own work use. Its values come
// from the host's clock (Vm::set_now, set_time_origin), which only moves between slices.
console.log(typeof performance, typeof performance.now, performance.now.length, performance.now.name);
console.log(typeof performance.timeOrigin, String(performance), Object.keys(performance).length);
const t0 = performance.now();
let s = 0;
for (let i = 0; i < 1000; i++) s += i;
const dt = performance.now() - t0;
console.log(typeof t0, dt >= 0, s);
console.log(Number.isInteger(Date.now()), Number.isInteger(new Date().getTime()));
