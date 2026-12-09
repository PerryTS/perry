- **Native-host builds: calls on globals no longer allocate an argument array.** In native-frontend-host
  (Feather) builds, a call such as `Math.min(a, b)`, `Object.entries(o)`, `Array.isArray(x)` or
  `document.createElement(t)` now reads the member and passes the arguments directly. It used to build an array and
  call through `Reflect.apply`, which copied the array back. Behaviour is unchanged, including getter order and the
  `this` value. Only calls with a spread argument still build the array. In a host-less run each such call takes
  36% fewer instructions. The estimate for the PerryCode workbench is at least 20 MB less array churn by idle+60s.
