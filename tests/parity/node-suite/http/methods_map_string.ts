import http from "node:http";
const methods = http.METHODS;
console.log(methods.map(method => method.toLowerCase())[0]);
