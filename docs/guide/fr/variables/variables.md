---
description: Employer des variables dans les adresses, les en-têtes et les corps, savoir quelle valeur gagne, en générer ou en demander.
---
# Variables

Écrivez un nom entre doubles accolades, et IamApi le remplace à l’envoi : `{{baseUrl}}/customers`. Cela marche dans l’adresse, les en-têtes, le corps, l’authentification et les chemins de fichiers. Pas d’espace dans les accolades.

Déclarez les variables dans le volet **Variables** (**Vars** quand le volet est étroit) d’une requête, d’un dossier, de la collection ou d’un environnement. Le volet montre aussi toutes les variables visibles de là, avec leur origine.

Pour en créer une vite, sélectionnez du texte dans un champ et appuyez sur <kbd>F2</kbd>. Sur une variable existante, <kbd>F2</kbd> change sa valeur.

## Quelle valeur gagne

Quand un nom existe à plusieurs niveaux, le plus proche de la requête l’emporte :

1. une valeur écrite par `bru.setVar` dans un [script](/fr/scripts/running), ou saisie à l’envoi ;
2. la requête ;
3. son dossier, puis le dossier au-dessus ;
4. l’environnement actif, puis ceux dont il [hérite](/fr/variables/environments#heriter-d-un-autre-environnement) ;
5. la collection ;
6. les variables globales.

Une valeur qu’un script écrit à un autre niveau, par `bru.setEnvVar` ou `bru.setCollectionVar` par exemple, prend la place de celle du fichier à ce niveau, pas plus haut.

Une variable secrète sans valeur cache les niveaux plus faibles : IamApi s’arrête au lieu d’envoyer une autre valeur.

## Une variable sans valeur

Rien ne part. IamApi nomme la variable qui manque et propose de lui donner une valeur, de passer à un environnement qui en a une, ou d’envoyer quand même avec les accolades telles quelles.

## Types et objets

Une variable est un texte. Pour changer cela, passez par la colonne **Type** de sa ligne : nombre, booléen, objet ou nul. Dans un script, `bru.getEnvVar` donne alors un nombre ou un objet, et non un texte.

Avec le type **objet**, une variable porte un objet JSON. Lisez-en une partie par un chemin : `{{customer.address.city}}` ou `{{items[0].id}}`.

Une variable peut en citer d’autres : avec `host` égal à `api.shop.example`, `baseUrl` peut valoir `https://{{host}}/v2`. Une valeur venue d’un secret ou d’un script n’est jamais relue pour y chercher des variables : elle part telle quelle.

## Valeurs générées

Ces noms donnent une nouvelle valeur à chaque emploi :

<!-- names: generated -->

| Nom | Valeur |
|---|---|
| `{{$guid}}`, `{{$randomUUID}}` | Un UUID au hasard |
| `{{$timestamp}}` | Les secondes depuis 1970 |
| `{{$isoTimestamp}}` | L’heure en UTC, comme `2027-01-03T10:12:00.000Z` |
| `{{$randomInt}}` | Un nombre entier de 0 à 1000 |
| `{{$randomBoolean}}` | `true` ou `false` |
| `{{$randomFirstName}}`, `{{$randomLastName}}`, `{{$randomFullName}}` | Un nom, pris dans une courte liste |
| `{{$randomUserName}}` | Un nom d’utilisateur |
| `{{$randomEmail}}`, `{{$randomExampleEmail}}` | Une adresse en `example.org` |
| `{{$randomHexColor}}` | Une couleur comme `#5b9bff` |

Dans un même champ, le même nom donne la même valeur. Les autres noms générés de Postman restent du texte et comptent comme manquants.

## Demander à chaque envoi

`{{?nom}}` pose une petite question avant l’envoi. Cela convient à un code à usage unique ou à un numéro de client. Pas à un secret : la valeur peut être lue par les scripts et n’est pas masquée.

## Variables globales

**Réglages → Envoi → Variables globales (JSON)** garde des valeurs pour toutes les collections de ce poste, dans un objet JSON. Elles sont enregistrées en clair : aucun secret ici.
