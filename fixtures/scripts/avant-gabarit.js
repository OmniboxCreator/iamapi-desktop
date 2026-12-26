// bru.interpolate et bru.sleep.
const url = bru.interpolate("{{base}}/clients/{{essais}}");
console.log(url);
console.log(bru.interpolate({ lien: "{{base}}", nombre: 1, liste: ["{{region}}"] }));
console.log(bru.interpolate("{{inconnue}} reste écrite"));
await bru.sleep(20);
console.log("après la pause", bru.isSafeMode());
setTimeout(() => console.log("minuterie"), 10);
