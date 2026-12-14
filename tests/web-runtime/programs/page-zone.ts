const date = new Date(Date.UTC(2026, 0, 15, 12, 0));
console.log(date.getHours(), date.getMinutes(), date.getTimezoneOffset());
console.log(new Date(2026, 6, 15, 12, 0).toISOString());
console.log(Intl.DateTimeFormat().resolvedOptions().timeZone);
console.log(Intl.DateTimeFormat().resolvedOptions().locale, navigator.language);
console.log(date.toLocaleTimeString());
console.log(new Intl.DateTimeFormat("en-US", { hour: "2-digit", minute: "2-digit" }).format(date));
console.log(date.toString().slice(0, 33));
