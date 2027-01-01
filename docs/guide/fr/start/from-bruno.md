---
title: Ouvrir une collection Bruno (OpenCollection YAML)
description: Ouvrir une collection Bruno dans IamApi, garder les deux outils, et connaître les différences.
---
# Venir de Bruno

Choisissez **Ouvrir un dossier** (<kbd>Ctrl</kbd> <kbd>O</kbd>) et prenez votre collection. Il n’y a rien à convertir : IamApi lit et écrit les mêmes fichiers YAML OpenCollection, ceux qui ont un `opencollection.yml` à la racine.

L’ancien format `.bru` n’est pas pris en charge. Dans Bruno, convertissez d’abord la collection en YAML.

Vous pouvez garder les deux outils sur le même dossier. IamApi ne change que les lignes que vous touchez : commentaires, ordre et champs inconnus du fichier restent.

## Ce qu’IamApi n’envoie pas encore

Les collections qui ont des requêtes GraphQL, gRPC ou WebSocket s’ouvrent normalement. Ces requêtes restent dans l’arbre et dans leurs fichiers, mais seules les requêtes HTTP peuvent partir.

## Ce qui diffère

| Sujet | Dans IamApi |
|---|---|
| Variables secrètes | Dans un [coffre](/fr/vault/vault) chiffré de ce poste. Saisissez-les une fois : celles de Bruno ne sont pas lues |
| Un secret et un nouveau serveur | [IamApi demande](/fr/vault/servers) avant qu’un secret parte vers un serveur pas encore accepté pour lui. Le premier serveur d’une collection est accepté sans question |
| Scripts | [Coupés jusqu’à votre accord](/fr/scripts/running) pour une collection. Chaque serveur qu’ils contactent s’accepte |
| `extends` dans un environnement | Suivi. Les variables viennent du parent quand elles manquent |
| `followRedirects`, `timeout` et autres réglages | Hérités aussi du dossier et de la collection |
| Authentification après une redirection vers un autre serveur | Non envoyée, sauf si `forwardAuthorizationHeader` vaut `true` |
| Adresse comme `/a/../b` | Envoyée telle quelle |
| `.env` | [Chaque clé demande votre accord](/fr/variables/dotenv) |
| Assertion sur une expression | Des chemins seulement, comme `res.body.items[0].id`. Tout JavaScript va dans un test |
| Valeurs écrites par un script | Elles restent en mémoire, quelle que soit la portée. Seul un secret peut se garder, avec `bru.setSecretVar` |

Negotiate (Kerberos) n’existe pas dans Bruno. IamApi l’écrit comme du NTLM avec le domaine `negotiate:`, que Bruno garde sans savoir s’en servir.

[La liste des fonctions de script](/fr/scripts/reference) nomme aussi les quelques-unes qui existent dans Bruno et pas encore ici.
