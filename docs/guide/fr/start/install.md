---
title: Installer sous Windows et Linux
description: Installer IamApi sous Windows ou Linux, contrôler le téléchargement, et choisir où vont ses données.
---
# Installer

IamApi fonctionne sous Windows x64 et Linux x64. Il n’y a pas de version pour macOS ni pour les processeurs ARM.

C’est une préversion non signée. Windows peut signaler un éditeur inconnu, et certaines entreprises bloquent ces programmes. Respectez les règles de votre poste, et utilisez des données de test.

Téléchargez les fichiers depuis [la page des versions](https://github.com/OmniboxCreator/iamapi-desktop/releases). Prenez `SHA256SUMS.txt` dans la même version.

## Windows

Le programme est un seul fichier `.exe`. Rien à installer, aucun droit d’administrateur. Il a besoin de Microsoft Edge WebView2, que la plupart des postes Windows ont déjà.

1. Rangez le fichier dans un dossier à vous.
2. Comparez son empreinte SHA-256 à celle de `SHA256SUMS.txt` :

   ```powershell
   Get-FileHash .\IamApi-*-windows-x64.exe -Algorithm SHA256
   Get-Content .\SHA256SUMS.txt
   ```

3. Ouvrez-le.

Avec [Scoop](https://scoop.sh), le projet a son propre dépôt :

```powershell
scoop bucket add iamapi https://github.com/OmniboxCreator/iamapi-desktop
scoop install iamapi/iamapi
```

IamApi n’est pas dans le catalogue public de WinGet. Les [notes d’installation](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/docs/install.md) disent comment employer le manifeste local du projet.

## Ubuntu 24.04

```sh
sha256sum --check --ignore-missing SHA256SUMS.txt
sudo apt install ./IamApi-*-linux-x64.deb
```

Le paquet ajoute une entrée au menu et la commande `iamapi`, qui ouvre l’application. Il recommande `gnome-keyring`, où se garde la clé du [coffre](/fr/vault/vault).

## Autres systèmes Linux

L’archive contient le même programme. Il emploie les bibliothèques du système : glibc 2.39 ou plus récent, GTK 3 et WebKitGTK 4.1. Seul Ubuntu 24.04 a été essayé.

```sh
sha256sum --check --ignore-missing SHA256SUMS.txt
tar -xzf IamApi-*-linux-x64.tar.gz
./iamapi
```

Si la fenêtre reste vide, voyez [Dépannage](/fr/help/troubleshooting#la-fenetre-reste-vide-sous-linux).

## La commande pour un terminal

Pour envoyer des requêtes ou jouer des tests depuis un terminal ou un outil d’intégration continue, un programme à part, `iamapi-cli`, est dans les mêmes versions. Voyez [Ligne de commande](/fr/help/command-line#installer).

## L’emporter avec ses données

Par défaut, réglages, brouillons et secrets vont dans le dossier de données de votre compte. Pour les garder à côté du programme, sur un disque à part par exemple, créez avant le premier lancement un dossier nommé `iamapi-data` à côté de lui. IamApi n’emploie alors que ce dossier.

La clé du coffre reste dans le trousseau de votre système : sur un autre poste, les secrets ne s’ouvrent pas et sont à saisir de nouveau, sauf si le coffre a une phrase de passe.

Ne le faites pas dans un dossier géré par un gestionnaire de paquets : une mise à jour pourrait l’effacer.

[Où est chaque fichier](/fr/help/data) · [Mettre à jour](/fr/help/update)
