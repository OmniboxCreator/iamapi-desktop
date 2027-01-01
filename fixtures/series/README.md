# Corpus de l'exécution en série

L'application et la commande jouent ces scénarios, et doivent rendre le même bilan.

| Fichier | Contenu |
|---|---|
| `collection/` | La collection, un dossier par sujet : connexion et cookie, sous-dossier, sauts, homonymes, échecs, requête appelée, itérations, données, étape inconnue, arrêt |
| `scenarios.json` | Un scénario par élément : options, bilan attendu, écarts voulus avec Bruno (`gaps`) |
| `donnees.csv`, `donnees.json`, `de-front.csv` | Trois lignes chacun ; les deux premiers portent les mêmes |
| `serveur.json` | Ce que répond le serveur : première route dont l'adresse convient et dont la requête contient tous les textes de `contains`, sinon 404 |
| `corpus.rs` | Le serveur, la copie de la collection réglée sur lui, et la réduction d'un bilan à ce qui ne change jamais |
| `releve.mjs`, `releve.json` | Ce que Bruno 4.4.0 fait des mêmes scénarios. Le script dit comment le lancer |

Options, avec les noms de `series::Plan` et `series::Filter` : `roots` (toute la collection sans elle), `deep` (vrai sans elle), `tags`,
`without`, `testedOnly`, `iterations` et `lanes` (1 sans elles), `data`, `bail`, et `failOnStatus` : un statut de 400 ou plus est un échec.
Environnement : `Essai`. Les scripts sont acceptés.

Une entrée attendue : chemin, itération à partir de 0, issue, statut, vérifications réussies ou non. À un arrêt, chaque requête qui restait à
jouer est `notRun`, itérations suivantes comprises : à partir de celle qui aurait joué ensuite, sans celles qui ont déjà joué dans cette
itération. Une requête enjambée n'a pas d'entrée.

Pour jouer un scénario, un programme d'essai inclut `corpus.rs` :

```rust
#[path = "…/fixtures/series/corpus.rs"]
mod corpus;

corpus::install(&folder, &corpus::serve());
// jouer, écrire le bilan avec `series::report::json`, puis :
assert_eq!(corpus::reduced(&report), scenario["expected"]);
```

L'essai `core/src/series/corpus.rs` vérifie le reste : le serveur, les chemins cités, et que chaque écart avec Bruno a sa raison.
