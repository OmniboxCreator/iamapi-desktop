---
description: Compiler soi-même la commande iamapi pour envoyer une requête et jouer ses tests depuis un terminal, avec des coffres externes.
---
# Ligne de commande (à compiler)

::: warning Absente du téléchargement
Les fichiers des versions ne contiennent que l’application. La commande ci-dessous est dans le code source : il faut la compiler. Sous Linux, la commande `iamapi` du paquet ouvre l’application, ce n’est pas celle-ci.
:::

La commande envoie une requête d’une collection, avec son environnement, ses secrets, ses scripts et ses tests. Elle n’exécute pas une collection entière.

## Compiler

Il faut Rust 1.99 ou plus récent et les outils de compilation de votre système.

```sh
git clone https://github.com/OmniboxCreator/iamapi-desktop
cd iamapi-desktop
cargo build --release -p iamapi-cli
```

Le programme est `target/release/iamapi`. Sous Linux, le paquet de l’application emploie déjà ce nom. Copiez donc le programme sous le nom `iamapi-cli` dans un dossier de votre `PATH`, et lancez-le depuis le dossier de la collection.

## Envoyer une requête

```sh
iamapi-cli run "Customers/List customers.yml" --env Local --scripts --fail
```

Le corps va sur la sortie standard, tout le reste sur la sortie d’erreur, secrets masqués. Le code de sortie vaut `0` si une réponse est arrivée et que toutes les vérifications passent, `1` pour un échec, `2` pour une option, un fichier ou un environnement inutilisable.

La commande ne demande jamais d’accord : quand il en faut un, elle s’arrête et dit quelle option ajouter. Dans un terminal, elle demande seulement une valeur qui manque : la phrase de passe du coffre, ou une variable `{{?nom}}`. Les jetons OAuth 2.0 et les cookies ne sont pas gardés d’une exécution à l’autre.

## Options

<!-- names: options -->

| Option | Effet |
|---|---|
| `--env <nom>` | Environnement |
| `--var <nom>=<valeur>` | Variable, plus forte que celles des fichiers. Peut se répéter |
| `--globals <JSON>` | Variables globales, dans un objet JSON |
| `--scripts` | Exécute scripts et vérifications. Seulement pour une collection de confiance |
| `--script-modules` | Avec `--scripts`, leur laisse lire les fichiers JS, CJS et JSON de la collection |
| `--allow-host <schéma://hôte:port>` | Laisse les secrets de la requête partir vers ce serveur |
| `--allow-proxy <hôte:port>` | Accepte le proxy de la collection |
| `--allow-dotenv <nom>` | Laisse la requête lire cette clé du `.env` |
| `--allow-secret-write <nom>` | Laisse les scripts changer ce secret |
| `--allow-session <schéma://hôte:port>` | Laisse ce serveur demander la session ouverte sur ce poste |
| `--allow-aws-profile <profil>@<schéma://hôte:port>` | Signe pour ce serveur avec ce profil AWS |
| `--allow-vault <nom>` | Laisse l’environnement lire ses secrets externes dans ce coffre |
| `--insecure` | Accepte un certificat invalide |
| `--output <fichier>` | Écrit le corps dans un fichier |
| `--fail` | Échoue si le statut vaut 400 ou plus |
| `-v` | Montre les en-têtes et le proxy |
| `--with <fichier.json>`, `--timeout <secondes>` | Pour `iamapi-cli script` seulement, voir plus bas |
| `-h`, `--help` | Aide |

La commande ouvre le coffre de l’application. Si une phrase de passe le protège, donnez-la dans `IAMAPI_PASSPHRASE`, sinon la commande la demande.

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
