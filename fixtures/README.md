# Corpus de référence

`collections/` : quatre collections OpenCollection au contenu inventé par nous (aucun fichier ne vient du dépôt de Bruno),
enregistrées par **Bruno 4.4.0** le 23 décembre 2026. 86 fichiers YAML et 5 fichiers annexes.

| Dossier | Contenu | Écrit par |
|---|---|---|
| `boutique/` | HTTP : verbes, corps, authentifications, paramètres, scripts, assertions, variables, valeurs délicates, dossiers imbriqués, 3 environnements | l'interface de Bruno |
| `protocoles/` | GraphQL, gRPC, WebSocket, application | l'interface de Bruno |
| `minimale/` | une collection et une requête réduites au strict nécessaire | l'interface de Bruno |
| `serialiseur/` | formes que l'interface efface ou transforme : description de requête, message WebSocket unique, fichier de script | le sérialiseur livré dans l'application, seul |

`octets/` : ce que Bruno 4.4.0 envoie, relevé par `spikes/bruno/octets/` et copié tel quel. `cas.json` et `cas2.json` sont les
requêtes, `releve.json` et `releve2.json` leurs octets, `releve3.json` ceux des fichiers de `collections/`. Les tests de `core::run`
envoient les mêmes requêtes ; `core/src/run/tests/ecarts.json` range par raison chaque écart voulu, ligne par ligne.

`releve4.mjs`, lui, vit ici : il envoie avec `bru` 4.4.0 les requêtes OAuth 2.0 du corpus et les cas de `cas4.json` (demandes de
jeton, cookies entre redirections), et note dans `releve4.json` tout ce que le serveur reçoit, dans l'ordre. Pour le refaire :
`npm install --ignore-scripts @usebruno/cli@4.4.0` dans un dossier vide, puis `node releve4.mjs <ce dossier> <fixtures> <sortie>`.

`releve5.mjs`, lui aussi ici, envoie les requêtes signées du corpus (AWS, OAuth 1.0, WSSE, EdgeGrid) et les cas de `cas5.json`.
L'heure, le nonce et l'hôte entrent dans une signature : `releve5.json` garde donc l'hôte et le port, et les tests refont le calcul
avec ce que Bruno a tiré. La clé RSA de test et les trois cas qu'elle signe vont dans `releve5-rsa.json`, que le dépôt public n'a pas : sans lui, les tests passent ces trois cas. Même commande que `releve4.mjs`.

`signatures/` : vecteurs officiels, copiés de `awslabs/aws-c-auth` et de `akamai/AkamaiOPEN-edgegrid-python` (Apache-2.0). Le champ
`source` donne la version exacte. Seul changement : chaque suite tient dans un fichier.

`postman/` : collections et environnements Postman écrits à la main pour les essais de `core::convert`, un fichier par sujet :
formes courantes (`boutique`), format 2.0 (`ancienne`), noms délicats (`noms`), authentifications, secrets (chaque valeur commence
par `SENT-`), fichier mal formé (`abimee`), et deux exports refusés (`format-1`, `archive`). `openam` est le cas courant à jouer en
entier : un script demande un jeton, la requête part avec ; la commande, la coquille et la vraie fenêtre le jouent. `releve.mjs`, qui dit comment le lancer,
écrit `bruno.json` (l'import de Bruno 4.4.0) et `octets.json` (ce que `bru run` envoie de nos conversions) ; `ecarts.json` range par
raison chaque différence.

`curl/` : commandes copiées de navigateurs, de documentations et de terminaux (`commandes.json`), et les octets que curl 8.14.1
envoie pour chacune (`releve.json`). L'essai `convert::curl::tests::proof` compare les nôtres, et dit comment refaire le relevé.

`scripts/` : scripts écrits d'après les exemples de la documentation de Bruno, et `releve.json`, ce que le moteur de `bru run` 4.4.0 en
fait. `releve.mjs`, qui dit comment le lancer, l'écrit ; `cli/tests/script/examples.rs` compare. De même `assertions.json`, `releve-assertions.mjs`
et `releve-assertions.json` pour les vérifications sans code, que compare `cli/tests/hooks/assertions.rs`.

`series/` : exécution en série. Une collection écrite à la main, son serveur, les scénarios que l'application et la commande jouent, et ce que
`bru run` 4.4.0 en fait. Voir son README.

`coffres/` : réponses de HashiCorp Vault 2.2.3 et d'OpenBao 2.7.4, relevées par `scripts/coffres-reels relever`, jetons retirés. Un titre,
le statut et l'adresse d'une redirection, puis le corps. Les faux serveurs des essais (`core::external`, `cli/tests/external`) les rejouent.

`pac/` : scripts de configuration du proxy, écrits par nous sur le modèle de ceux d'entreprises : grande liste de domaines, réseaux,
répartition et secours, table et expressions régulières, calendrier, fonctions de Microsoft, ancien jeu de caractères, et scripts fautifs.
Leurs premières lignes disent la réponse attendue pour chaque adresse : `//=`, que Windows doit donner aussi, `//~`, où il s'écarte ou ne
sait pas, `//!`, l'erreur attendue. `core/src/net/tests/pac/corpus.rs` les joue, et sous Windows les compare à `WinHttpGetProxyForUrl`. Les
fonctions de Firefox (`ascii_pac_utils.js`) ont donné les mêmes réponses le 26 décembre 2026, sauf pour celles de Microsoft, qu'il n'a pas.
Ajoutés ensuite : les masques incomplets et les nombres octaux, lus comme Windows, et les motifs `(a|b)` ou `[0-9]`, que Windows ne lit pas
mais que Chromium et Edge 159 lisent comme ici.

## Production

`spikes/bruno/src/corpus.mjs` décrit le contenu. `enregistrer.mjs` l'écrit en JSON, l'ouvre dans l'application, puis modifie,
enregistre, remet et enregistre à nouveau chaque fichier. Toute la mise en forme vient donc de Bruno. Le résultat est ensuite rouvert
dans un Bruno neuf : aucune erreur, aucun fichier touché. Deux productions de suite donnent les mêmes octets.

Sélectionner `protocoles/gRPC en flux.yml` affiche une erreur de connexion : sa socket Unix n'existe pas, c'est attendu.

**Ne pas modifier ces fichiers à la main** : changer `corpus.mjs` et relancer (voir `spikes/bruno/README.md`).

## À savoir

- Lire en YAML 1.2 (schéma « core ») : `yes`, `2026-12-23`, `---` et `<<` y sont écrits sans guillemets et sont des textes. On y trouve
  aussi `|2-`, `|2+` et une tabulation dans un texte nu (`boutique/Écritures délicates/`).
- 75 des 82 fichiers de l'interface sont identiques à ce que donne le sérialiseur seul. Les 7 autres : `description: ""` dans les
  4 environnements, une description de paramètre et une de requête perdues, un message WebSocket passé en liste.
- 6 fichiers s'écartent du schéma officiel (0.16.1), tels que Bruno les écrit : `port: ""` dans un proxy vide, `request.actions`
  dans une collection ou un dossier, authentification `akamai-edgegrid`.
- Les hôtes en `.exemple.test` n'existent pas. Certificats et clés cités ne sont volontairement pas fournis. Aucun vrai secret.
- Absents du corpus : commentaires, champs inconnus et fichiers mal formés, puisque Bruno les efface. Voir `spikes/bruno/jeu/annotee`.
