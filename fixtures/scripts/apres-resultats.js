// bru.getTestResults : tous les tests déjà joués, réussis compris.
test("réussi", () => { expect(1).to.equal(1); });
test("raté", () => { expect(1).to.equal(2); });
test("réussi plus tard", async () => { await Promise.resolve(); expect(res.getStatus()).to.equal(201); });
const { summary, results } = await bru.getTestResults();
console.log(summary);
console.log(results.map((one) => [one.description, one.status, one.error]));
