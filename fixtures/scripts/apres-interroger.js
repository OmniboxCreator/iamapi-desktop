// res('…') : chemins et filtre. Son corps à lui est dans contexte.json.
console.log(res("client.nom"), res("client.commandes[1].id"), res("client.commandes.id"));
console.log(res("..prix"), res("client..articles[0].id"));
console.log(res("client.commandes[?]", { id: 1 }));
console.log(res("client.commandes[?]", (o) => o.id > 1 && { numero: o.id }));
console.log(res("client.commandes[?].id", () => null) === undefined, res("absent.rien") === undefined);
console.log(res("client[?]", (c) => c.nom === "Ada").nom, res("client[?]", (c) => c.nom === "Bob") === undefined);
