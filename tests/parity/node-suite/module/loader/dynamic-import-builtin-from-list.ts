// The names of the imported builtins are elements of an array.
for (const name of ["crypto", "node:zlib", "string_decoder", "querystring"]) {
  const module: any = await import(name);
  if (name === "crypto") console.log(module.createHash("md5").update("a").digest("hex"));
  else if (name === "node:zlib") console.log(module.gunzipSync(module.gzipSync("text")).toString());
  else if (name === "string_decoder") console.log(new module.StringDecoder("utf8").write(new Uint8Array([97])));
  else console.log(module.parse("a=1").a);
}
