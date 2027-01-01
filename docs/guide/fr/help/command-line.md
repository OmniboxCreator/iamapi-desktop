---
title: Ligne de commande pour exécuter des requêtes et des tests d’API
description: Installer la commande iamapi-cli pour envoyer une requête, ou jouer un dossier ou une collection entière avec ses tests, depuis un terminal ou en intégration continue.
---
# Ligne de commande

`iamapi-cli` envoie une requête, ou joue un dossier ou une collection entière, avec son environnement, ses secrets, ses scripts et ses tests. C’est un programme à part, pour Windows x64 et Linux x64 : il n’a pas besoin de l’application et n’ouvre aucune fenêtre. La commande `iamapi`, que posent le paquet Linux et Scoop, est l’application.

## Installer

Téléchargez l’archive de votre système et `SHA256SUMS.txt` depuis [la page des versions](https://github.com/OmniboxCreator/iamapi-desktop/releases), dans la même version. Rangez les deux dans le même dossier.

Sous Linux, avec glibc 2.28 ou plus récent (Debian 11, Ubuntu 20.04, Red Hat 8 et après, pas Alpine) :

```sh
sha256sum --check --ignore-missing SHA256SUMS.txt
tar -xzf iamapi-cli-*-linux-x64.tar.gz iamapi-cli
./iamapi-cli --help
```

Sous Windows, dans PowerShell. La première commande doit répondre `True` :

```powershell
Select-String -Quiet -Path SHA256SUMS.txt -Pattern (Get-FileHash .\iamapi-cli-*-windows-x64.zip).Hash
Expand-Archive .\iamapi-cli-*-windows-x64.zip -DestinationPath iamapi-cli
.\iamapi-cli\iamapi-cli.exe --help
```

Déplacez le programme dans un dossier de votre `PATH` pour le lancer de partout. Pour l’installer dans un pipeline ou un conteneur, voyez [Intégration continue](/fr/help/continuous-integration).

Pour le construire vous-même, il faut Rust 1.99 ou plus récent : lancez `cargo build --release -p iamapi-cli` dans le code source. Le programme est alors `target/release/iamapi`.

## Envoyer une requête

```sh
iamapi-cli run "Customers/List customers.yml" --env Local --scripts --fail
```

Le corps va sur la sortie standard, tout le reste sur la sortie d’erreur, secrets masqués. Le [code de sortie](#codes-de-sortie) dit ce qui s’est passé.

La commande ne demande jamais d’accord : quand il en faut un, elle s’arrête et dit quelle option ajouter. Dans un terminal, elle demande seulement une valeur qui manque : la phrase de passe du coffre, ou une variable `{{?nom}}`. Les jetons OAuth 2.0 et les cookies ne sont pas gardés d’une exécution à l’autre.

## Jouer un dossier ou une collection

```sh
iamapi-cli run . --env Local --scripts
iamapi-cli run Customers --env Local --scripts --bail --reporter-junit rapport.xml
```

Donnez un dossier, celui de la collection (`.`), ou plusieurs chemins de la même collection. Les requêtes jouent dans l’ordre de l’application, sous-dossiers compris. Les cookies, et les variables écrites par des scripts, passent d’une requête à la suivante. Un script change la suite avec `bru.runner.setNextRequest`.

Chaque requête finie a sa ligne, avec ses vérifications en échec dessous. Une console Windows montre `√` et `×` à la place de `✓` et `✗`. Puis vient le bilan :

```text
✓ GET Customers/List customers · 200 · 12 ms · Tests 2/2
✗ POST Customers/Create a customer · 400 · 9 ms · Tests 0/1
    ✗ the customer is created
      AssertionError: expected 400 to equal 201 (Customers/Create a customer.yml:2:25)
✓ GET Customers/Read a customer · 404 · 7 ms

Série en échec · Shop / Customers · Local
Réussies 2 · Échouées 1 · Sautées 0 · Pas jouées 0 · Tests 2/3 · 64 ms
Réponses en erreur (400 ou plus) qu’aucun test ne vérifie : 1. Pour les compter comme des échecs : --fail.
```

Sans `--scripts`, aucun test ne joue, et le bilan le dit. Une série où rien n’a joué est un échec. Un script qui demande une suite qui n’existe pas aussi.

Quand un accord manque, plus rien ne part. Quand un secret n’a pas de valeur, sa requête échoue et les autres jouent.

## Répéter avec des données

`--iteration-count 3` joue le tout trois fois. `--data` joue le tout une fois par ligne d’un fichier `.csv`, ou par objet d’une liste `.json` :

<<< @/examples/series/customers.csv

Chaque colonne est une variable, ici `{{id}}`. Un script lit toute la ligne avec `bru.runner.iterationData` :

<<< @/examples/series/look-up.yml

```sh
iamapi-cli run look-up.yml --env Local --scripts --data customers.csv --parallel 2
```

Les valeurs d’un fichier CSV sont des textes. Celles d’un fichier JSON gardent leur type.

Une itération continue avec les cookies et les variables de la précédente. Avec `--parallel`, plusieurs itérations jouent en même temps et chacune commence sans rien.

## Écrire des rapports

`--reporter-junit` écrit le format que lisent les outils d’intégration continue, `--reporter-html` une page à ouvrir dans un navigateur, `--reporter-json` un fichier pour vos propres programmes. Vous pouvez demander les trois. Ils sont écrits même si vous arrêtez la série avec <kbd>Ctrl</kbd>+<kbd>C</kbd>.

Un rapport contient les adresses, les statuts, les durées, les vérifications et les erreurs, secrets connus masqués. `--reporter-details` ajoute les en-têtes et les corps, coupés au-delà de 64 Kio.

::: warning Avant de partager un rapport détaillé
Une réponse peut contenir une valeur que rien ne déclare secrète, comme un jeton que le serveur vient de créer. Lisez d’abord le rapport.
:::

[En intégration continue](/fr/help/continuous-integration), il n’y a pas de coffre à ouvrir. Donnez chaque secret avec `--var`, et dites où il peut aller :

```sh
iamapi-cli run . --env Staging --scripts --var apiKey="$API_KEY" \
  --allow-host https://staging.example.org --reporter-junit rapport.xml
```

## Options

<!-- names: options -->

| Option | Effet |
|---|---|
| `--env <nom>` | Environnement |
| `--var <nom>=<valeur>` | Variable, plus forte que celles des fichiers. Peut se répéter |
| `--globals <JSON>` | Variables globales, dans un objet JSON |
| `--scripts` | Exécute scripts et vérifications. Seulement pour une collection de confiance |
| `--script-modules` | Avec `--scripts`, leur laisse lire les fichiers JS, CJS et JSON de la collection |
| `--allow-host <schéma://hôte:port>` | Laisse les secrets de la requête, et son jeton OAuth 2.0, partir vers ce serveur |
| `--allow-proxy <hôte:port>` | Accepte le proxy de la collection |
| `--allow-dotenv <nom>` | Laisse la requête lire cette clé du `.env` |
| `--allow-secret-write <nom>` | Laisse les scripts changer ce secret |
| `--allow-session <schéma://hôte:port>` | Laisse ce serveur demander la session ouverte sur ce poste |
| `--allow-aws-profile <profil>@<schéma://hôte:port>` | Signe pour ce serveur avec ce profil AWS |
| `--allow-vault <nom>` | Laisse l’environnement lire ses secrets externes dans ce coffre |
| `--insecure` | Accepte un certificat invalide |
| `--output <fichier>` | Écrit le corps d’une requête seule dans un fichier |
| `--fail` | Compte un statut de 400 ou plus comme un échec |
| `-v` | Montre les en-têtes et le proxy |
| `--with <fichier.json>`, `--timeout <secondes>` | Pour `iamapi-cli script` seulement, voir plus bas |
| `-h`, `--help` | Aide |

Celles-ci valent pour une série de requêtes. Avec `--iteration-count`, `--data` ou un rapport, une requête seule en devient une.

<!-- names: options -->

| Option | Effet |
|---|---|
| `--tags <a,b>` | Ne joue que les requêtes qui ont une de ces étiquettes, la leur ou celle d’un dossier |
| `--exclude-tags <a,b>` | Écarte celles qui ont une de ces étiquettes, même si `--tags` les garde |
| `--tests-only` | Avec `--scripts`, ne joue que celles qui ont un test ou une vérification |
| `--no-subfolders` | Laisse les sous-dossiers de côté |
| `--iteration-count <n>` | Joue le tout `n` fois, 10 000 au plus |
| `--data <fichier>` | Joue le tout une fois par ligne d’un fichier `.csv` ou `.json` |
| `--parallel <n>` | Joue `n` itérations en même temps, 20 au plus |
| `--delay <ms>` | Attend entre deux requêtes, même d’une itération à l’autre |
| `--bail` | S’arrête au premier échec |
| `--reporter-json <fichier>`, `--reporter-junit <fichier>`, `--reporter-html <fichier>` | Écrit un rapport. Peuvent aller ensemble |
| `--reporter-details` | Ajoute les en-têtes et les corps aux rapports |

[Dans l’application](/fr/collections/run), les mêmes choix sont dans les **Options** du volet **Exécuter**.

Si vous venez de `bru run` : les sous-dossiers jouent sans `-r`, `--data` remplace `--csv-file-path` et `--json-file-path`, `--var` remplace `--env-var`, `--parallel` attend un nombre, et les rapports laissent les en-têtes et les corps de côté tant que vous ne les demandez pas.

La commande ouvre le coffre de l’application. Si une phrase de passe le protège, donnez-la dans `IAMAPI_PASSPHRASE`, sinon la commande la demande.

## Codes de sortie

| Code | Sens |
|---|---|
| `0` | Tout a réussi |
| `1` | Une requête, un test ou un script a échoué, ou rien n’a joué |
| `2` | La ligne de commande ne convient pas : option inconnue, options qui ne vont pas ensemble, fichier qui ne peut pas s’écrire |
| `3` | Un fichier ou la collection est illisible |
| `4` | L’environnement est introuvable |
| `5` | Le fichier de données est illisible |
| `6` | Un accord ou un secret manque. Le message le nomme |
| `130` | Vous avez arrêté la commande, ou laissé une question sans réponse |

Si une série a plusieurs raisons d’échouer, le plus grand code l’emporte. Un fichier illisible parmi ceux d’un dossier ne fait échouer que sa requête.

## Lire un coffre externe

La commande lit HashiCorp Vault, OpenBao (moteur KV) et 1Password. L’application, pas encore : elle le dit quand une requête a besoin d’un tel secret.

L’environnement nomme les emplacements, jamais les valeurs :

<<< @/examples/external-secrets.yml

Une requête emploie ensuite `{{payment.key}}`, où `key` est une clé du secret.

```sh
export VAULT_ADDR=https://vault.example:8200
iamapi-cli run pay.yml --env Production --allow-vault https://vault.example:8200
```

`VAULT_TOKEN` et `VAULT_NAMESPACE` sont lues aussi. Pour 1Password, définissez `OP_SERVICE_ACCOUNT_TOKEN` et ajoutez `--allow-vault 1password` ; le programme `op` doit être installé.

## Essayer un script seul

`iamapi-cli script fichier.js` joue un script avec une requête vide et écrit son journal. `--with` donne un fichier JSON avec une requête, une réponse et des variables d’exemple.
