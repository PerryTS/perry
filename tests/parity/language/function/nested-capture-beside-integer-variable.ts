// A nested closure shares variables with an integer that neither it nor the
// closure around it reads. `base` sorts first, so it stands for them all.
function pick(options: any) {
  var size = options.size;
  return size >= 32 ? 32 : 24;
}

function run(step: any, times: any) {
  var sum = 0;
  for (var i = 1; i <= times; i++) sum += step(i);
  return sum;
}

function make(options: any) {
  var base = pick(options),
    state = [2];
  function reset(value: any) {
    state = [base];
  }
  return {
    reset: reset,
    next: function (times: any) {
      return run(function () {
        return (state = [state[0] + 1]), state[0];
      }, times);
    },
    deep: function (times: any) {
      return run(function () {
        return run(function () {
          return (state = [state[0] * 2]), state[0];
        }, 2);
      }, times);
    },
  };
}

const m = make({ size: process.argv.length + 40 });
console.log(m.next(2), m.next(3));
m.reset(null);
console.log(m.next(1), m.deep(2), m.next(1));
const small = make({ size: 1 });
small.reset(null);
console.log(small.next(1), small.deep(1));
