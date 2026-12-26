// Les messages d'échec que l'utilisateur lit.
test("égalité", () => expect(res.getStatus()).to.equal(200));
test("objets", () => expect(res.getBody().data).to.eql({ token: "autre", user: null }));
test("liste", () => expect(res.getBody().roles).to.include("lecteur"));
test("propriété", () => expect(res.getBody()).to.have.property("email"));
test("type", () => expect(res.getBody().id).to.be.a("string"));
test("texte", () => expect(res.getBody().nom).to.match(/^B/));
test("message choisi", () => expect(res.getBody().prix, "prix du client").to.be.below(10));
test("assert", () => assert.strictEqual(res.getBody().id, "42", "identifiant"));
test("négation", () => expect(res.getBody().nom).to.not.equal("Ada"));
test("erreur", () => res.getBody().absent.champ);
test("json", () => expect("texte").to.be.json);
