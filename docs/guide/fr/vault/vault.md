---
title: Coffre chiffré pour clés d’API et jetons
description: Garder mots de passe, jetons et clés dans le coffre chiffré de ce poste, jamais dans les fichiers d’une collection.
---
# Le coffre

Mots de passe, jetons et clés vont dans un fichier chiffré de votre poste. La collection ne garde que le nom de la variable : elle peut donc se partager.

## Ranger un secret

- Dans un champ d’authentification, tapez la valeur et appuyez sur <kbd>Entrée</kbd>. IamApi la met au coffre, crée une variable secrète dans l’environnement actif, ou dans la collection s’il n’y en a pas, et écrit son nom dans le champ : `{{token}}` pour un jeton, `{{password}}` pour un mot de passe.
- Dans la liste des variables, appuyez sur le cadenas de la ligne, puis tapez la valeur.
- Quand une valeur manque, cochez **C’est un secret : le garder dans le coffre** dans la question qui s’affiche.

Une variable ordinaire peut passer au coffre plus tard, avec le même cadenas. Si sa valeur a déjà été validée dans Git, l’historique la montre encore : changez-la aussi sur le serveur.

À côté d’un secret, vous pouvez l’afficher, le copier sans l’afficher, le remplacer ou l’oublier.

## Un secret a sa place

Le même nom peut avoir une valeur par environnement, dossier, requête ou collection. C’est ainsi que `apiKey` a une valeur en recette et une autre en production.

Un secret est aussi rattaché à la collection. Une copie du dossier ne le reçoit pas avant que vous ayez [répondu à une question](/fr/collections/git#deux-copies-du-meme-depot).

## Comment il est protégé

Le fichier est chiffré par XChaCha20-Poly1305. Sa clé est gardée par votre système : le Gestionnaire d’identification sous Windows, ou le trousseau (Secret Service) sous Linux.

Si votre système n’a pas de trousseau, IamApi propose une phrase de passe. Elle est demandée une fois par ouverture d’IamApi, au premier secret employé. Oubliée, elle ne se retrouve pas : il faudrait saisir de nouveau les secrets.

Les secrets sont masqués dans les réponses, le journal des scripts et les messages d’erreur. IamApi demande avant d’en envoyer un [à un nouveau serveur](/fr/vault/servers).

Toute personne qui se sert de votre session sur ce poste peut ouvrir IamApi et les voir. Le coffre protège vos fichiers et votre dépôt, pas un poste laissé ouvert.

## Limites

- Le coffre ne s’ouvre que sur ce poste, avec votre compte. Ce n’est pas un moyen de partager des secrets : employez l’outil de votre entreprise.
- Un secret de HashiCorp Vault ou de 1Password n’est pas lu par l’application. Voyez [Ligne de commande](/fr/help/command-line).
- Un cookie, un jeton reçu par OAuth 2.0 et une valeur écrite par un script restent en mémoire. Ils disparaissent à la fermeture d’IamApi.
