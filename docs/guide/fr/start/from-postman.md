---
title: Passer de Postman à IamApi
description: Exporter une collection Postman, l’importer, lire le rapport, et retrouver les mêmes fonctions sous leur nouveau nom.
---
# Venir de Postman

Exportez votre collection de Postman au format 2.1, puis importez le fichier. IamApi montre ce qu’il va créer avant d’écrire quoi que ce soit, et l’import s’annule.

1. Dans Postman, exportez la collection, et chaque environnement que vous employez.
2. Dans IamApi, choisissez **Importer un fichier** sur le premier accueil. Si une collection ou un onglet est déjà ouvert, appuyez sur <kbd>Ctrl</kbd> <kbd>K</kbd> et choisissez-le là. Prenez la collection.
3. Lisez le rapport. Chaque requête est **Repris**, **En partie** ou **Non repris**, avec la raison.
4. Choisissez **Importer** et le dossier où ira la collection.
5. Dans l’arbre, faites un clic droit sur la collection, choisissez **Importer un fichier ici**, et importez chaque environnement.
6. Envoyez une requête vers un serveur de test et comparez avec Postman.

[Ce que reprend l’import, ligne par ligne](/fr/postman/import)

Vous hésitez encore ? [Ce qui change quand on remplace Postman](https://omniboxcreator.github.io/iamapi-desktop/alternative-postman.html)

## La même chose sous un autre nom

| Dans Postman | Dans IamApi |
|---|---|
| Collection dans le cloud ou dans l’application | Un dossier de votre disque, un fichier YAML par requête |
| Fork, pull request, workspace | [Git](/fr/collections/git) et votre revue de code habituelle |
| Environnement | [Environnement](/fr/variables/environments), un fichier dans `environments` |
| Valeur courante d’une variable | Variable secrète, dans [le coffre](/fr/vault/vault) |
| Coffre de Postman | [Le coffre](/fr/vault/vault). `{{vault:nom}}` devient `{{vault_nom}}` |
| Pre-request Script, Post-response | [Scripts](/fr/scripts/running), **Avant la requête** et **Après la réponse** |
| `pm.*` | `bru.*`, `req.*` et `res.*`, [traduits par l’import](/fr/postman/scripts) |
| Visualizer | [Une page faite par un script](/fr/scripts/recipes#montrer-un-tableau-ou-une-page) |
| Collection Runner | [**Exécuter…**](/fr/collections/run) dans le menu d’un dossier ou d’une collection |
| Newman, Postman CLI | [La commande](/fr/help/command-line), aussi [en intégration continue](/fr/help/continuous-integration) |
| Console | **Résultats** pour les messages des scripts, **Chronologie** pour la requête envoyée |

## Ce qui fonctionne autrement

- Les scripts attendent votre accord. Ils ne s’exécutent qu’après votre autorisation pour une collection, et chaque serveur qu’ils contactent s’accepte une fois. Vos secrets restent maîtrisés même si un collègue change un script.
- IamApi ne peut pas lire les valeurs du coffre de Postman. Après l’import, saisissez vous-même les variables `vault_…`.
- Une variable écrite par un script reste en mémoire. `pm.environment.set` change la valeur jusqu’à la fermeture de l’application. Elle n’est jamais écrite dans un fichier.
- Il n’y a ni surveillance, ni serveur factice dans cette version. Voyez [Limites connues](/fr/help/limits).
