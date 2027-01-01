---
description: Autoriser les scripts d’une collection, savoir quand chacun s’exécute, accepter leurs serveurs et lire ce qu’ils ont fait.
---
# Exécuter des scripts

Un script est du JavaScript qui s’exécute avant l’envoi d’une requête ou après sa réponse. Il s’écrit dans le volet **Scripts** d’une requête, d’un dossier ou de la collection. Il ne s’exécute qu’une fois autorisé.

![Un script demande un jeton, et les résultats montrent les tests et le journal](/images/scripts-fr.webp)

## Autoriser les scripts d’une collection

Cochez **Exécuter les scripts et tests de « … » jusqu’à la fermeture de l’application**. Faites-le seulement si vous connaissez l’auteur de la collection : ses scripts peuvent lire ses secrets, modifier ses requêtes et en envoyer d’autres.

- L’accord finit à la fermeture d’IamApi. Décochez la case pour le finir plus tôt : ce que les scripts ont écrit est alors oublié.
- Sans lui, la requête part et ses scripts et tests sont ignorés. La ligne de l’adresse le dit.
- Si un script a changé hors de l’application, après un `git pull` par exemple, IamApi demande de nouveau.
- La requête doit être enregistrée dans une collection.

Une seconde case, **Autoriser aussi la lecture des fichiers JS, CJS et JSON de cette collection, y compris node_modules**, est nécessaire pour `require('./fichier.js')`.

## Accepter chaque serveur

La première fois qu’un script contacte un serveur, IamApi montre l’adresse et demande. La même question vient pour la requête elle-même quand un script l’a préparée après avoir lu un secret, la réponse à une requête qu’il a envoyée, ou ce que répond votre poste ou votre réseau. Un seul refus arrête tout l’envoi.

Ces accords sont gardés avec la collection, sur votre poste. [Les revoir ou les retirer](/fr/vault/servers#revoir-et-retirer).

Dans un [environnement protégé](/fr/variables/environments#proteger-des-donnees-reelles), chaque écriture envoyée par un script demande aussi une confirmation.

Dans tout environnement, un script qui change un secret du coffre demande d’abord, une fois par secret jusqu’à la fermeture de l’application.

## Quand s’exécute chaque script

1. **Avant la requête** : la collection, puis les dossiers, puis la requête.
2. La requête part.
3. **Après la réponse** : la requête, puis les dossiers, puis la collection. À chacun de ces niveaux, les [valeurs à garder](/fr/scripts/assertions#garder-une-valeur-sans-code) viennent juste après les scripts.
4. Les [vérifications sans code](/fr/scripts/assertions).
5. Les tests : la requête, puis les dossiers, puis la collection.

Chaque script commence avec un moteur neuf : une `const` de l’un est inconnue du suivant. Pour passer une valeur, employez `bru.setVar`.

Une collection peut garder partout l’ordre collection, dossiers, requête : dans son volet **Scripts**, mettez **Scripts d’après et tests** sur **De la collection à la requête**. Bruno lit le même réglage, dans `opencollection.yml` :

<<< @/examples/sequential.yml

## Jouer plusieurs requêtes

Pour jouer un dossier ou une collection entière avec ses tests, voyez [Exécuter un dossier ou une collection](/fr/collections/run).

## Ce qui reste d’un envoi au suivant

Les valeurs écrites avec `bru.setVar`, `bru.setEnvVar` et semblables restent en mémoire jusqu’à la fermeture d’IamApi, à part pour chaque environnement. Elles ne sont jamais écrites dans les fichiers de la collection, et s’affichent parmi les autres variables.

## Lire les résultats

**Résultats** montre chaque test, réussi ou échoué, puis le **Journal des scripts** avec `console.log`. Une erreur dit si le script est celui de la collection, d’un dossier ou de la requête, puis donne le fichier et la ligne de chaque appel, et le texte autour de la ligne fautive.

Un script qui échoue avant la requête, ou un `test()` en échec à ce moment, arrête l’envoi. Un échec après la réponse marque seulement le résultat.

## Limites

- 30 secondes par script. Le temps que vous mettez à répondre à une question ne compte pas.
- 16 Mio pour un corps remis à un script, 256 Mio de mémoire.
- 1 000 résultats et lignes de journal, ou 1 Mio, par envoi.
- 1 Mio ou 1 024 valeurs gardées entre les envois.
- 10 requêtes qui s’appellent l’une l’autre avec `bru.runRequest`, et 100 en tout.

Les scripts s’exécutent dans un processus à part, sans accès à votre disque, aux autres programmes ni à la fenêtre. Il n’y a ni `window`, ni `process`, ni `fs`.
