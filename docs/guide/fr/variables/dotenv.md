---
description: Lire des clés d’un fichier .env dans une requête ou un script, après votre accord.
---
# Le fichier `.env`

Placez un fichier `.env` à la racine de la collection et employez une clé avec `{{process.env.API_KEY}}`. Dans un script, appelez `bru.getProcessEnv('API_KEY')`.

<<< @/examples/dotenv.txt

<<< @/examples/uses-dotenv.yml

## Deux questions

IamApi demande avant de lire une clé, puis avant de l’envoyer à un serveur. Chaque réponse vaut pour une clé, ou pour une clé et un serveur, jusqu’à la fermeture de l’application. Une collection reçue de quelqu’un d’autre ne peut donc pas lire votre `.env` à votre insu.

Les valeurs sont masquées comme les secrets du coffre.

## Ce que le fichier peut contenir

- Un `NOM=valeur` par ligne. `export` devant le nom est admis.
- Un nom fait de lettres, de chiffres et de `_`, qui ne commence pas par un chiffre.
- Des guillemets autour de la valeur : `"`, `'` ou un accent grave.
- Les lignes et les fins de ligne qui commencent par `#` sont des commentaires. Mettez entre guillemets une valeur qui contient `#`.

Une valeur sur plusieurs lignes n’est pas prise en charge, et les échappements comme `\n` restent du texte. Une seule ligne illisible, ou une clé demandée qui manque, arrête l’envoi : aucune clé du fichier n’est lue. `$AUTRE` dans une valeur reste tel quel.

## Ce qu’il ne fait pas

- Les variables d’environnement de votre système ne sont jamais lues : `{{process.env.PATH}}` n’a pas de valeur.
- Seul le fichier nommé `.env` à la racine de la collection est lu.
- Ne le validez pas dans Git. IamApi ajoute `.env` au [`.gitignore`](/fr/collections/git#que-valider) de la collection, et ne touche pas à une règle déjà là, `!.env` comprise. Un fichier que Git suit déjà le reste : retirez-le avec `git rm --cached .env`.
- Préférez [le coffre](/fr/vault/vault), qui est chiffré, sauf si d’autres outils ont besoin de ce fichier.
