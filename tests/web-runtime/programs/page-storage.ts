localStorage.setItem("visits", String(Number(localStorage.getItem("visits") ?? "0") + 1));
if (localStorage.getItem("visits") === "1") {
    localStorage.setItem("gone", "soon");
    localStorage.setItem("kept", "ünï 🙂");
} else {
    localStorage.removeItem("gone");
}
sessionStorage.setItem("session", "only");
console.log(localStorage.getItem("visits"), localStorage.length, Object.keys(localStorage).sort().join());
console.log(localStorage.getItem("kept"));
