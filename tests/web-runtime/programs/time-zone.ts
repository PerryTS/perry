const local = new Date(2026, 0, 15, 12, 30);
console.log(local.getTime(), local.getTimezoneOffset(), local.getHours());
console.log(new Date(0).getHours(), new Date(0).getMinutes());
console.log(Intl.DateTimeFormat().resolvedOptions().timeZone);
console.log(process.env.TZ);
