async function main() { console.log((await new Promise(r=>setTimeout(r, 1))) === undefined) }
main()
