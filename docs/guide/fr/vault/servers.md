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

## Le jeton OAuth 2.0

Le navigateur donne parfois un jeton sans rien afficher, et ce jeton ouvre ce que votre compte ouvre. IamApi demande donc pour chaque serveur qui le recevrait, même le premier. L’accord donné pour un secret ne vaut pas pour le jeton. Dans la ligne de commande, c’est `--allow-host`.

Quand l’adresse elle-même vient d’un secret, l’accord pour le jeton dure jusqu’à la fermeture de l’application : l’écrire sur le disque montrerait cette adresse.

## Ce que montre la question

Seule est masquée la partie de l’adresse qui vient de vos propres secrets, et la question le dit. Si vous n’avez pas saisi ce secret vous-même, après un import par exemple, affichez-le avant d’accepter. Tout ce que la collection, un script ou un fichier de données a choisi se lit, même rangé dans une variable au nom de secret. Si un script a changé la valeur d’un secret au coffre et que l’adresse l’emploie, IamApi refuse sans rien demander : saisissez cette valeur vous-même.

## Les scripts ont leur propre liste

Un script peut lire tous les secrets de la collection, et ce qui répond sur votre poste ou votre réseau. Ses serveurs s’acceptent donc pour l’ensemble des scripts, un serveur à la fois : pour une requête que le script envoie lui-même, et pour une requête qu’un script a préparée après avoir lu un secret, la réponse à une requête qu’il a envoyée, ou ce que répond votre poste ou votre réseau. Un seul refus arrête tout l’envoi. Voyez [Exécuter des scripts](/fr/scripts/running).

## Revoir et retirer

Faites un clic droit sur la collection dans l’arbre, choisissez **Modifier**, ouvrez **Réglages**, et choisissez **Afficher les autorisations** sous **Serveurs autorisés**. La croix retire un accord : IamApi demandera de nouveau la prochaine fois.

La même liste montre les autres accords donnés à cette collection sur ce poste :

- **Proxy de la collection** : [celui qu’elle a choisi](/fr/network/proxy), une fois accepté ;
- **Session ouverte sur ce poste** : chaque serveur qui la reçoit, avec [NTLM ou Kerberos](/fr/auth/digest-ntlm-kerberos) ;
- **Jeton OAuth 2.0** : chaque serveur qui le reçoit ;
- **Profil AWS facturation**, avec le nom du vôtre : chaque serveur pour lequel ce [profil du poste](/fr/auth/signatures) signe ;
- **Certificat non contrôlé** : chaque requête dont le [certificat du serveur](/fr/network/certificates) n’est pas contrôlé. La croix remet le contrôle.

## La question vous surprend ?

Refusez. Comparez ensuite l’adresse avec celle que vous attendiez, et regardez les derniers changements de la collection dans Git.
