---
title: Des requêtes d’API en fichiers YAML (OpenCollection)
description: À quoi ressemble une collection sur le disque, comment IamApi range et nomme les fichiers, et ce qu’il ne touche jamais.
---
# Fichiers d’une collection

Une collection est un dossier avec un fichier `opencollection.yml`. Chaque requête est un fichier YAML que l’on peut lire, copier et modifier à la main. Le format est [OpenCollection](https://www.opencollection.com), celui de Bruno.

```text
shop/
├── opencollection.yml        nom, en-têtes communs, authentification, scripts
├── iamapi.json               identité de la collection, pour le coffre
├── environments/
│   ├── Local.yml
│   └── Staging.yml
└── Customers/
    ├── folder.yml            ce que le dossier transmet à ses requêtes
    ├── List customers.yml
    └── Create a customer.yml
```

## Une requête

<<< @/examples/shop/Customers/List customers.yml

`http` est ce qui part, `runtime` porte les variables, les tests et les scripts, `settings` le délai et les redirections. `seq` est la place dans l’arbre.

## Ce qu’un dossier transmet

Ouvrez un dossier ou la collection depuis l’arbre avec **Modifier**. Les en-têtes, variables, authentification, scripts et réglages écrits là valent pour toutes les requêtes placées dessous, sauf si un niveau plus proche dit autre chose.

<<< @/examples/shop/opencollection.yml

## Créer, déplacer, supprimer

Faites un clic droit dans l’arbre, ou [passez par le clavier](/fr/requests/shortcuts#dans-l-arbre-des-collections). On peut glisser une requête dans un autre dossier, mais pas dans une autre collection.

- Un nom que refuse un système est adapté : `GET /customers?` donne le fichier `GET -customers-.yml`. Le nom entier reste dans le fichier.
- Un fichier existant n’est jamais remplacé : un nom déjà pris reçoit un numéro.
- **Mettre à la corbeille** emploie la corbeille du système : le fichier peut être restauré. Un disque sans corbeille, comme un partage réseau, refuse au lieu de supprimer.
- Les secrets suivent une requête ou un dossier renommé ou déplacé dans IamApi.

## Modifier le texte d’un fichier

Certains champs n’ont pas encore de formulaire. Ouvrez la recherche (<kbd>Ctrl</kbd> <kbd>K</kbd>) et choisissez **Ouvrir le texte**, puis **Revenir au formulaire** quand vous avez fini. Un fichier illisible s’ouvre aussi en texte, avec la ligne fautive.

IamApi ne réécrit que ce que vous changez. Les commentaires, l’ordre et les champs qu’il ne connaît pas restent.

## Ce qui n’est pas montré

- Les fichiers et dossiers cachés, `node_modules` et `target`.
- Les dossiers cités dans `extensions.bruno.ignore`, dans `opencollection.yml`.
- Les fichiers qui ne finissent pas par `.yml`. `.yaml` n’est pas lu, comme dans Bruno.

Si un dossier a trop de fichiers, IamApi le dit et vous demande d’ignorer ceux dont vous n’avez pas besoin. La limite est de 100 000 fichiers et dossiers.
