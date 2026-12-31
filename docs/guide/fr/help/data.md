---
description: Où IamApi garde réglages, brouillons, secrets et journal, ce qui passe par le réseau, et comment tout sauvegarder ou effacer.
---
# Données et vie privée

Vos collections restent où vous les avez mises. Tout le reste est dans un seul dossier de votre poste. Il n’y a ni compte, ni télémétrie, ni synchronisation.

## Où sont les fichiers

| Système | Dossier de données |
|---|---|
| Windows | `%LOCALAPPDATA%\IamApi` |
| Linux | `~/.local/share/iamapi`, ou `$XDG_DATA_HOME/iamapi` |
| Portable | `iamapi-data`, à côté du programme |

**Réglages → À propos** montre le chemin exact. Seul votre compte peut lire ce dossier.

| Fichier | Contenu |
|---|---|
| `coffre.bin` | [Le coffre](/fr/vault/vault), chiffré, avec les serveurs acceptés pour chaque secret |
| `iamapi.sqlite` | Onglets ouverts, brouillons, liste des collections, environnements protégés, et ce que vous avez accepté pour chaque collection : fichiers, certificats, proxys, serveurs des scripts, sessions, profils AWS, requêtes dont le certificat n’est pas contrôlé |
| `reglages.json` | Réglages, variables globales comprises, en clair |
| `journal.txt` | Journal des erreurs, sans secret ni contenu de requête. 1 Mio au plus |
| `reponses` | Réponses de la session, effacées à la fermeture de l’application |
| `webview` | Fichiers de travail du composant qui dessine la fenêtre |

Un brouillon ne contient jamais un secret en clair. Une valeur tapée et pas encore rangée au coffre reste en mémoire : IamApi vous prévient avant de se fermer.

## Ce qui passe par le réseau

IamApi ne contacte un serveur que si vous le demandez :

- le serveur d’une requête que vous envoyez, et ceux vers lesquels il redirige ;
- le serveur OAuth 2.0 de cette requête, et les serveurs contactés par ses scripts, une fois acceptés ;
- le proxy, et l’adresse de son script de configuration, à l’envoi ;
- GitHub Pages, quand vous choisissez **Vérifier maintenant**. Seul le numéro de la dernière version est lu, par une connexion directe, sans votre proxy. Votre version n’est pas transmise.

Les liens vers le projet s’ouvrent dans votre navigateur. La fenêtre elle-même n’a pas accès au réseau.

Les requêtes portent `User-Agent: IamApi/` et la version. On peut [le changer ou le retirer](/fr/requests/build#en-tetes).

## Sauvegarder

1. Fermez IamApi.
2. Copiez vos collections, sauf si Git s’en charge déjà.
3. Copiez le dossier de données.

La clé du coffre est dans le trousseau de votre système : sur un autre poste, `coffre.bin` ne s’ouvre pas, et les secrets se saisissent de nouveau. Un coffre protégé par une phrase de passe s’y ouvre avec elle.

## Tout effacer

Fermez IamApi et supprimez le dossier de données. Supprimez ensuite l’entrée nommée `IamApi` dans le Gestionnaire d’identification (Windows) ou dans votre trousseau (Linux). Vos collections ne sont pas touchées.
