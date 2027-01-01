---
description: Chercher une nouvelle version d’IamApi, l’installer et garder ses données.
---
# Mettre à jour

Ouvrez **Réglages → À propos** et choisissez **Vérifier maintenant**. IamApi dit s’il existe une version plus récente. Il ne télécharge et n’installe jamais rien de lui-même. La vérification part droit vers GitHub Pages, sans votre proxy : là où un proxy est obligatoire, elle échoue ; ouvrez alors la page des versions.

1. Lisez [les notes de la version](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/CHANGELOG.md), surtout ce qu’il faut faire avant la mise à jour.
2. Fermez IamApi, et [sauvegardez vos collections et le dossier de données](/fr/help/data#sauvegarder).
3. Téléchargez le nouveau fichier depuis [la page des versions](https://github.com/OmniboxCreator/iamapi-desktop/releases) et contrôlez son empreinte SHA-256, comme à [la première installation](/fr/start/install).
4. Remplacez l’ancien :
   - sous Windows, remplacez le `.exe` ;
   - avec Scoop, lancez `scoop update iamapi` ;
   - sous Ubuntu, installez le nouveau `.deb` par-dessus l’ancien ;
   - avec l’archive, extrayez-la de nouveau.

Vos réglages, vos brouillons et vos secrets sont gardés. En mode portable, laissez le dossier `iamapi-data` à côté du nouveau programme.

## Revenir à une version précédente

Si une version plus récente a déjà changé le format des données, l’ancienne refuse de les ouvrir et n’y change rien. Remettez votre sauvegarde en place.

## Cette documentation

Elle décrit la dernière version publiée, dont le numéro est en haut de la page. Pour savoir ce qui a changé depuis la vôtre, lisez les notes de version.
