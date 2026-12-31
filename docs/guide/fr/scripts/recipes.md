---
description: Des scripts prêts à l’emploi - demander un jeton, enchaîner des requêtes, signer, attendre un traitement, partager du code, ranger un secret et montrer un tableau.
---
# Recettes de scripts

Chaque script ci-dessous est joué contre un serveur local à chaque version d’IamApi. Copiez-en un, puis changez les adresses et les noms. Ils emploient une variable `baseUrl` de l’environnement actif.

Pour les exécuter, [autorisez d’abord les scripts de la collection](/fr/scripts/running).

## Tester une réponse

Dans le volet **Scripts**, choisissez **Tests** dans le menu du haut, ou **Après la réponse** :

<<< @/examples/scripts/tests-basic.js

Contrôler toute une structure avec un schéma JSON :

<<< @/examples/scripts/tests-schema.js

## Demander un jeton avant la requête

Avant la requête, sur la collection ou un dossier pour servir à toutes les requêtes placées dessous :

<<< @/examples/scripts/before-token.js

Pour ne le demander que si le précédent a expiré :

<<< @/examples/scripts/before-token-kept.js

Si votre serveur parle OAuth 2.0, [le formulaire](/fr/auth/oauth2) le fait sans script.

## Employer une valeur d’une requête dans la suivante

Après la réponse de la première :

<<< @/examples/scripts/after-id.js

Écrivez ensuite `{{customerId}}` dans l’adresse de la seconde. La valeur reste jusqu’à la fermeture d’IamApi.

Pour jouer la première requête depuis la seconde :

<<< @/examples/scripts/before-run-request.js

Un script de la collection s’exécute aussi dans la requête qu’il appelle. Contrôlez d’abord `req.getName()` si cela tournerait en rond.

## Changer le corps avant l’envoi

<<< @/examples/scripts/before-body.js

## Signer la requête

<<< @/examples/scripts/before-sign.js

## Ne pas envoyer

<<< @/examples/scripts/before-skip.js

## Attendre la fin d’un traitement

Après la réponse qui a lancé le traitement :

<<< @/examples/scripts/after-wait.js

Un script s’arrête au bout de 30 secondes.

## Partager du code entre requêtes

Placez un fichier dans la collection, par exemple `lib/money.js` :

<<< @/examples/shop/lib/money.js

Chargez-le ensuite. Le chemin part de la racine de la collection :

<<< @/examples/scripts/before-module.js

Il faut pour cela le second accord, **Autoriser aussi la lecture des fichiers JS, CJS et JSON de cette collection, y compris node_modules**.

## Poser un cookie

<<< @/examples/scripts/before-cookie.js

## Garder un secret renouvelé

`refreshToken` doit déjà être déclarée comme variable secrète. IamApi demande avant de remplacer sa valeur :

<<< @/examples/scripts/after-secret.js

## Montrer un tableau ou une page

Un tableau va dans **Résultats** :

<<< @/examples/scripts/after-table.js

Une page est un modèle Handlebars. **Ouvrir la page** la montre dans sa propre fenêtre :

<<< @/examples/scripts/after-page.js

La page ne joint pas le réseau d’elle-même. IamApi va chercher les scripts, feuilles de style et images qu’elle demande, une bibliothèque de graphiques par exemple, après vous avoir demandé pour chaque serveur. Ce serveur peut recevoir ce que la page montre, et il est ensuite accepté pour tous les scripts de la collection.

## Écrire dans le journal

<<< @/examples/scripts/before-log.js

Les lignes s’affichent dans le **Journal des scripts** de **Résultats**. Les secrets y sont masqués.
