---
title: Certificats clients et autorités d’entreprise
description: Comprendre un certificat refusé, ajouter l’autorité de son entreprise, couper le contrôle pour un serveur de test, et présenter un certificat client.
---
# Certificats

IamApi contrôle le certificat de chaque serveur `https` avec les autorités de votre système. Si le certificat est refusé, rien ne part, et l’erreur dit exactement pourquoi : expiré, mauvais nom, autorité inconnue.

Il faut TLS 1.2 ou 1.3. Les versions plus anciennes sont vulnérables et ne sont pas prises en charge.

## L’autorité de votre entreprise est inconnue

Premier choix : installez-la dans votre système, et IamApi s’en sert.

Sinon, ouvrez **Réglages → Certificats** et choisissez son fichier sous **Autorité ajoutée (PEM)**. Elle compte **En plus de celles du système**, ou **À leur place**.

Si l’erreur nomme une autorité *intermédiaire*, le serveur a oublié d’envoyer une partie de sa chaîne. C’est à la personne qui l’administre de le corriger.

## Un serveur de test avec son propre certificat

- Si le certificat est sa propre autorité, vous pouvez l’ajouter comme celle d’une entreprise. IamApi fera alors confiance aussi à tout autre serveur qu’il a signé.
- Sinon, mettez **Certificat du serveur** sur **Non contrôlé** dans les réglages de la requête. Ce choix reste sur votre poste, jamais dans la collection, et ne vaut que pour le serveur de cette adresse.
- Pour essayer une seule fois, choisissez **Envoyer sans vérifier** dans l’erreur.

**Réglages → Envoi → Certificats des serveurs** coupe le contrôle pour toutes les requêtes. Évitez-le : quelqu’un placé sur le réseau pourrait alors lire vos jetons.

## Certificats client

Certains serveurs vous demandent de présenter un certificat. Dans **Réglages → Certificats**, choisissez **Ajouter un certificat client**, puis donnez le serveur et le fichier :

- PEM, avec la clé dans le même fichier ou dans un autre ;
- PFX (PKCS #12).

**Serveur** accepte un nom, `*` et un port : `api.exemple.fr`, `*.interne:8443`. La phrase de passe va au [coffre](/fr/vault/vault).

Une collection ou un environnement peut avoir les siens, que toute l’équipe partage. Ouvrez la collection ou l’environnement avec **Modifier**, puis **Réglages**, et choisissez **Ajouter un certificat client**. Ils passent avant ceux des réglages d’IamApi, et s’écrivent dans le fichier :

<<< @/examples/network/certificates.yml

Gardez la clé hors de Git, ou protégée par une phrase de passe. Un certificat hors du dossier de la collection demande votre accord une fois. Le choisir avec **Choisir…** le donne.

## Limites

- Les clés RSA de 2048 à 8192 bits, ECDSA P-256, P-384 et P-521, et Ed25519 sont prises en charge. L’erreur donne la commande `openssl` qui convertit une ancienne clé.
- Un certificat du magasin de Windows ou d’une carte à puce ne peut pas servir de certificat client.
- Le serveur doit demander le certificat à l’ouverture de la connexion. Certains ne le demandent qu’après avoir lu la requête ; l’erreur dit alors ce que leur administration peut changer.
