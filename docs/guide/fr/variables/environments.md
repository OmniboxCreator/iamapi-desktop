---
description: Envoyer la même requête à son poste, à la recette et à la production grâce aux environnements, et protéger ceux qui ont des données réelles.
---
# Environnements

Un environnement est un jeu de variables pour un serveur : local, recette, production. Les requêtes emploient `{{baseUrl}}`, et vous changez de cible sans y toucher.

1. Appuyez sur <kbd>Ctrl</kbd> <kbd>E</kbd> et choisissez **Nouvel environnement**.
2. Nommez-le et ajoutez ses variables, `baseUrl` par exemple.
3. Appuyez de nouveau sur <kbd>Ctrl</kbd> <kbd>E</kbd> pour passer de l’un à l’autre.

Le nom de l’environnement actif est toujours à côté du bouton d’envoi. La couleur de l’interface le suit. Elle vient du nom, ou de la couleur que vous choisissez, écrite dans le fichier et partagée avec votre équipe.

![Les variables d’un environnement, dont une secrète, sa couleur et sa protection](/images/environment-fr.webp)

## Protéger des données réelles

Cochez **Demander avant d’écrire** dans les réglages d’un environnement. Toute requête autre que GET, HEAD et OPTIONS demande alors une confirmation, avec l’adresse exacte. La demande d’un jeton OAuth 2.0 et les écritures envoyées par des scripts la demandent aussi.

![La confirmation montrée avant un POST en production](/images/production-fr.webp)

Ce choix reste sur votre poste. Vos collègues font le leur.

## Le fichier

Chaque environnement est un fichier du dossier `environments` de la collection. Son nom est celui du fichier.

<<< @/examples/shop/environments/Local.yml

`apiKey` est secrète : seul son nom est dans le fichier, et sa valeur est dans [le coffre](/fr/vault/vault).

## Hériter d’un autre environnement

Un environnement peut prendre les variables d’un autre et n’en changer que quelques-unes. Ouvrez-le avec **Modifier**, et choisissez **Ajouter un parent** sous **Hérite de**. Dans le fichier, c’est `extends` :

<<< @/examples/shop/environments/Staging.yml

Ici, `currency` et `apiKey` viennent de `Local`. Un secret hérité est celui du parent : `apiKey` a ici la valeur saisie pour `Local`. Déclarez-le aussi dans `Staging` pour lui donner la sienne. Il peut y avoir plusieurs parents : le dernier l’emporte sur les autres. La flèche en fait monter un.

Si le parent n’existe pas, ou si deux environnements s’étendent l’un l’autre, IamApi le dit et n’envoie rien.

## Aucun environnement

On peut aussi travailler **Sans environnement**. Seules servent alors les variables de la collection, des dossiers et des requêtes, avec les variables globales.
