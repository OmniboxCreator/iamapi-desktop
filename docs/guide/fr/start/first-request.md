---
description: Envoyer une requête dans IamApi, lire la réponse, l’enregistrer dans une collection et vérifier son statut.
---
# Envoyer une première requête

Tapez une adresse dans le champ de l’accueil et appuyez sur <kbd>Entrée</kbd>. Aucun compte, rien à configurer.

Vous pouvez aussi y coller une commande `curl`, prise dans une documentation ou dans l’onglet réseau d’un navigateur. Si tout ce qu’elle contient est pris en charge, IamApi l’ouvre et l’envoie. Sinon, il ouvre la requête, dit ce qui n’a pas été repris, et n’envoie rien. Voyez [Coller une commande curl](/fr/requests/curl).

![La requête à gauche, la réponse à droite, et l’arbre des collections à côté](/images/request-fr.webp)

## Essayer avec des exemples prêts

Sur l’accueil vide, choisissez **Découvrir IamApi**, puis **Prévisualiser les exemples** et **Importer**. Vous obtenez une petite collection avec deux GET et un POST. L’import fonctionne hors ligne. L’envoi contacte `jsonplaceholder.typicode.com`, un service public : utilisez uniquement des données fictives.

## Enregistrer la requête

Une requête se range dans une *collection*, qui est un dossier ordinaire de votre disque.

**Créer une collection** est sur le premier accueil, tant qu’aucune collection ni aucun onglet n’est ouvert. Une fois votre première requête ouverte, fermez-la pour y revenir.

1. Fermez l’onglet de votre requête (<kbd>Ctrl</kbd> <kbd>W</kbd>) et choisissez **Ne pas enregistrer**.
2. Choisissez **Créer une collection**. Donnez-lui un nom et une place, par exemple dans le dépôt de votre API.
3. Appuyez sur <kbd>Ctrl</kbd> <kbd>N</kbd>, tapez de nouveau l’adresse et envoyez.
4. Appuyez sur <kbd>Ctrl</kbd> <kbd>S</kbd>, nommez la requête et choisissez la collection ou l’un de ses dossiers.

Pour ne taper l’adresse qu’une fois, créez la collection avant votre première requête.

IamApi écrit un fichier YAML lisible par requête. Tant que vous n’enregistrez pas, vos modifications sont gardées en brouillon : fermer l’application ne les perd pas.

## Vérifier le statut tout seul

1. Ouvrez le volet **Tests** de la requête et choisissez **Ajouter une assertion**.
2. Gardez `res.status`, `eq` et `200`.
3. Cochez **Exécuter les scripts et tests de « … » jusqu’à la fermeture de l’application** et répondez **Autoriser**. Sans cet accord, ni test ni script ne s’exécute.
4. Renvoyez et ouvrez **Résultats** dans la réponse.

On peut vérifier bien plus que le statut : voyez [Vérifier sans code](/fr/scripts/assertions).

## Ensuite

- [Employer la même requête sur plusieurs serveurs](/fr/variables/environments) avec les environnements.
- [Garder un jeton hors de vos fichiers](/fr/vault/vault) avec le coffre.
- [Partager la collection par Git](/fr/collections/git).
