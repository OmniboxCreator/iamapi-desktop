---
title: Authentification NTLM, Kerberos et Digest
description: Envoyer une requête à une API qui demande NTLM, Kerberos (Negotiate) ou Digest, avec un compte ou avec la session ouverte sur ce poste.
---
# Digest, NTLM et Kerberos

Avec ces méthodes, le serveur refuse d’abord la requête et demande une preuve. IamApi répond de lui-même : vous voyez une seule réponse, et la **Chronologie** dit quelle méthode a servi.

::: warning Pas essayé sur un vrai réseau d’entreprise
NTLM et Kerberos sont essayés contre des serveurs montés pour cela, pas encore sur un vrai domaine Windows. Si quelque chose échoue, [dites-le-nous](https://github.com/OmniboxCreator/iamapi-desktop/issues) avec des noms fictifs.
:::

## Digest

Saisissez un nom et un mot de passe. MD5, SHA-256 et SHA-512-256 sont pris en charge, avec ou sans `-sess`.

## NTLM

Saisissez un nom, un mot de passe et, au besoin, un domaine. Le compte peut aussi s’écrire `DOMAINE\nom`.

Sous Windows, laissez le nom et le mot de passe vides pour employer la session ouverte sur ce poste. Sous Linux, NTLM demande toujours un compte.

## Negotiate (Kerberos)

Sans nom ni mot de passe, IamApi emploie la session Windows ou, sous Linux, le ticket obtenu par `kinit`. Sinon, écrivez le compte `DOMAINE\nom` ou `nom@domaine`.

- Sous Linux, il faut la bibliothèque Kerberos MIT : paquet `libgssapi-krb5-2` sous Debian et Ubuntu, `krb5-libs` sous Fedora.
- Employez le nom sous lequel le serveur est déclaré dans le domaine. Une adresse IP ou un alias est souvent refusé.
- Sous Windows, sans ticket Kerberos, le système peut employer NTLM à la place. La réponse le dit.

Bruno n’a pas ce type. IamApi l’écrit sous une forme que Bruno garde :

<<< @/examples/auth/negotiate.yml

## Votre session se demande, elle ne se donne jamais en silence

Un serveur malveillant pourrait se servir de votre session pour se faire passer pour vous. Avant de la présenter à un serveur pour la première fois, IamApi demande. L’accord ne vaut que pour ce serveur, et `http` et `https` à part. Il est retenu pour cette collection sur ce poste, et il n’y a [pas encore d’écran pour le retirer](/fr/help/limits#secrets).

## Corps et connexion

Tant que le serveur ne vous a pas accepté, IamApi annonce le corps sans l’envoyer, et la plupart des serveurs le reçoivent alors une seule fois. Certains le réclament aussitôt et le reçoivent deux fois ; la requête, elle, ne s’exécute qu’une fois.

NTLM a besoin de tout l’échange sur une seule connexion. Un équipement qui la coupe entre les deux fait échouer l’authentification.
