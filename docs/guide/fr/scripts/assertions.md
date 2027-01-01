---
title: Tester une réponse d’API sans code
description: Vérifier une réponse sans écrire de code - expressions, tous les opérateurs, valeurs, et un exemple complet.
---
# Vérifier sans code

Ouvrez **Tests** et choisissez **Ajouter une assertion**. Une ligne a trois parties : ce qu’il faut regarder, comment comparer, et la valeur attendue. Le résultat s’affiche dans **Résultats** après chaque envoi.

![Trois vérifications dans le volet Tests, et l’accord qui leur permet de s’exécuter](/images/assertions-fr.webp)

| Expression | Opérateur | Valeur attendue |
|---|---|---|
| `res.status` | `eq` | `200` |
| `res.body.items[0].name` | `eq` | `Ada Martin` |
| `res.responseTime` | `lt` | `500` |

Cochez d’abord **Exécuter les scripts et tests de « … » jusqu’à la fermeture de l’application** : rien ne s’exécute sans cet accord.

## Ce que l’on peut regarder

- `res.status`, `res.statusText`, `res.responseTime`, `res.url`
- `res.headers.content-type`, quelle que soit la casse du nom
- `res.body` et tout chemin dedans : `res.body.address.city`, `res.body.items[0].id`, `res.body['first name']`
- `res('items[*].id')`, une [recherche dans le corps](/fr/scripts/reference#chercher-dans-le-corps)
- `req.method`, `req.url`, `req.headers`, `req.body`

Une expression est un chemin, pas du code. Pour un calcul, écrivez un [test](/fr/scripts/recipes#tester-une-reponse).

## Tous les opérateurs

<!-- names: operators -->

| Opérateur | Réussit quand la valeur |
|---|---|
| `eq`, `equals` | est égale à celle attendue. Objets et listes se comparent par leur contenu |
| `neq`, `notEquals` | est différente |
| `gt`, `gte` | est plus grande, ou plus grande ou égale |
| `lt`, `lte` | est plus petite, ou plus petite ou égale |
| `between` | est entre deux bornes, comprises : `200, 299` |
| `in`, `notIn` | est, ou n’est pas, dans une liste : `200, 201` |
| `contains`, `notContains` | contient, ou ne contient pas, un texte ou un élément |
| `startsWith`, `endsWith` | commence ou finit par un texte |
| `matches`, `notMatches` | correspond, ou non, à une expression régulière : `^ada@` ou `/^ada@/i` |
| `length` | a cette longueur, pour un texte ou une liste |
| `isEmpty`, `isNotEmpty` | est un texte, une liste ou un objet vide, ou non vide |
| `isNull` | vaut `null` |
| `isDefined`, `isUndefined` | existe, ou non |
| `isTruthy`, `isFalsy` | compte comme vraie, ou comme fausse : `0`, `''`, `null` et `false` comptent comme faux |
| `isJson` | est un objet ou une liste JSON |
| `isNumber`, `isString`, `isBoolean`, `isArray` | est de ce type |

Les opérateurs qui commencent par `is` n’ont pas de valeur attendue. `equals` et `notEquals` viennent de fichiers faits par d’autres outils : le menu écrit `eq` et `neq`.

## La valeur attendue

- `200` est un nombre, `true` un booléen, `null` est nul.
- `"200"`, entre guillemets, est un texte.
- `[1, 2]` et `{"a": 1}` se comparent par leur contenu.
- Les `{{variables}}` sont remplacées.
- Les espaces autour de la valeur ne comptent pas.

Si la réponse porte un texte comme `"007"`, la valeur attendue `007` se lit aussi comme un texte.

## Garder une valeur sans code

Une connexion rend un jeton dont la requête suivante a besoin ? Ouvrez **Scripts**, choisissez **Valeurs à garder** dans le menu, puis **Garder une valeur** :

| Expression | Variable | Portée |
|---|---|---|
| `res.body.token` | `token` | **Toutes les requêtes** |
| `res.headers.location` | `createdUrl` | **Environnement** |

La requête suivante emploie `{{token}}`. La valeur reste en mémoire jusqu’à la fermeture d’IamApi, et n’est jamais écrite dans les fichiers. Comme les vérifications, cela demande votre accord pour exécuter les scripts de la collection. Un dossier ou une collection peut garder une valeur pour toutes ses requêtes.

## Dans le fichier

<<< @/examples/operators.yml

Cette requête réussit entièrement avec le client d’exemple qui sert à essayer cette documentation.
