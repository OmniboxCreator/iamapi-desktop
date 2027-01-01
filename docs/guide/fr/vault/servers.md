---
title: Demander avant d’envoyer un secret à un nouveau serveur
description: Pourquoi IamApi demande avant qu’un secret parte vers un serveur pas encore accepté pour lui, et comment revoir ou retirer ces accords.
---
# Serveurs acceptés

IamApi demande avant qu’un secret parte vers un serveur qui n’est pas encore accepté pour lui. Il montre le serveur et le nom des secrets, et attend votre réponse. Refusez, et rien ne part.

L’adresse vient de la collection, et un `git pull` peut la changer. Sans cette question, une ligne modifiée suffirait à envoyer votre jeton ailleurs.

## Quand il ne demande pas

- Le premier envoi d’une collection qui porte des secrets, sur ce poste : son serveur est accepté tel quel. Dans une collection reçue, lisez l’adresse réelle sous le champ d’adresse avant ce premier envoi.
- Un secret encore jamais parti, quand il va vers un serveur déjà accepté pour un autre secret de la collection.
- Un serveur de votre propre poste, comme `localhost` : rien n’en sort.
- Une requête qui n’est dans aucune collection : vous avez écrit son adresse vous-même.

## Ce que couvre un accord

- Ces secrets et ce serveur seulement : nom, port et `http` ou `https`. Un accord pour `http://` vaut aussi pour le même serveur en `https://`, jamais l’inverse.
- Votre poste seulement. Rien n’est écrit dans la collection.
- Jusqu’à ce que vous le retiriez. Pour une clé du [fichier `.env`](/fr/variables/dotenv), jusqu’à la fermeture de l’application.

Une redirection n’emporte pas un secret vers un autre serveur sans un accord pour celui-ci.

## Les scripts ont leur propre liste

Un script peut lire tous les secrets de la collection. Ses serveurs s’acceptent donc pour l’ensemble des scripts, un serveur à la fois : pour une requête que le script envoie lui-même, et pour une requête qu’un script a préparée après avoir lu un secret. Un seul refus arrête tout l’envoi. Voyez [Exécuter des scripts](/fr/scripts/running).

## Revoir et retirer

Faites un clic droit sur la collection dans l’arbre, choisissez **Modifier**, ouvrez **Réglages**, et choisissez **Afficher les autorisations** sous **Serveurs autorisés**. La croix retire un accord : IamApi demandera de nouveau la prochaine fois.

## La question vous surprend ?

Refusez. Comparez ensuite l’adresse avec celle que vous attendiez, et regardez les derniers changements de la collection dans Git.
