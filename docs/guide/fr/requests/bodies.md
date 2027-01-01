---
description: Envoyer du JSON, du XML, du texte, un formulaire, des fichiers ou un fichier binaire comme corps d’une requête.
---
# Corps et fichiers

Ouvrez le volet **Corps** et choisissez le type. IamApi ajoute le `Content-Type` qui convient, sauf si vous écrivez le vôtre dans les en-têtes.

| Type | `Content-Type` envoyé |
|---|---|
| **JSON** | `application/json` |
| **XML** | `application/xml` |
| **Texte** | `text/plain` |
| **Formulaire** | `application/x-www-form-urlencoded` |
| **Formulaire multipart** | `multipart/form-data`, avec sa limite |
| **Fichier binaire** | Le type que vous écrivez, sinon `application/octet-stream` |

Un corps part avec n’importe quelle méthode, GET compris.

## JSON et XML

L’éditeur marque la première erreur et dit ce qui manque. Il ne vous arrête pas : le texte part tel quel, ce qui permet aussi d’essayer comment un serveur réagit à un corps faux. **Mettre en forme** présente le texte sans changer ni les nombres ni les `{{variables}}`.

<<< @/examples/shop/Customers/Create a customer.yml

IamApi envoie aussi les commentaires. Le JSON ne les admet pas, et la plupart des serveurs les refusent.

## Formulaires et fichiers

Dans un **Formulaire multipart**, le bouton de la colonne des fichiers joint un ou plusieurs fichiers à un champ. Le type de chaque fichier se devine à son nom ; vous pouvez en écrire un autre par champ.

Un **Fichier binaire** est le corps entier. Les fichiers sont lus pendant l’envoi : leur taille ne compte pas.

## Fichiers hors de la collection

Une collection peut venir de quelqu’un d’autre. Elle ne doit pas pouvoir envoyer un fichier privé de votre poste. Donc :

- un fichier placé dans le dossier de la collection part sans question ;
- un fichier d’ailleurs, ou caché (son nom ou celui de son dossier commence par un point), demande votre accord. Le choisir avec le bouton de la colonne des fichiers le donne. Un chemin tapé à la main, ou reçu avec la collection, le demande à l’envoi : **Autoriser et envoyer**. L’accord ne vaut que pour ce fichier, sur ce poste ;
- un fichier du dossier de données d’IamApi est toujours refusé.

Pour voir ou retirer ces accords, faites un clic droit sur la collection dans l’arbre, choisissez **Modifier**, puis ouvrez **Réglages** : **Fichiers autorisés hors du dossier**.

Écrivez les chemins à partir de la collection, avec `/` : `files/photo.png` marche sous Windows comme sous Linux.
