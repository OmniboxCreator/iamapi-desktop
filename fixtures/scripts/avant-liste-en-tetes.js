// req.headerList : lire, ajouter, remplacer, retirer par nom ou par condition, fusionner.
const list = req.headerList;
console.log(list.get("x-interne"), list.has("X-Trace"), list.has("absent"), list.count());
console.log(list.one("content-type"));
console.log(list.toString());
list.remove((header) => header.key === "X-Interne");
console.log(list.has("X-Interne"));
list.add({ key: "X-A", value: "1" });
list.add("X-B: 2");
list.upsert("X-A", "3");
list.populate([{ key: "X-A", value: "gardé" }, { key: "X-C", value: "4" }]);
console.log(list.all());
list.assimilate([{ key: "X-B", value: "5" }, { key: "X-D", value: "6" }], true);
console.log(list.toObject());
list.repopulate([{ key: "Content-Type", value: "application/json" }, { key: "X-Fin", value: "oui" }]);
console.log(list.map((header) => header.key));
