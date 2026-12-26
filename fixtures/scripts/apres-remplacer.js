// res.setBody : les tests qui suivent voient ce corps.
const rawBody = res.getBody();
res.setBody({
  statut: rawBody.status,
  utilisateur: rawBody.data?.user ?? null,
});
test("corps remplacé", () => {
  expect(res.getBody()).to.deep.equal({ statut: "pending", utilisateur: null });
});
