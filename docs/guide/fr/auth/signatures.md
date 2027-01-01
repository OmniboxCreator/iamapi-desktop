---
description: Signer des requêtes pour AWS, OAuth 1.0, Akamai EdgeGrid et WSSE.
---
# Requêtes signées

Ces méthodes signent l’adresse, certains en-têtes et le corps avec une clé, au lieu d’envoyer un mot de passe. La signature se calcule au moment même de l’envoi : l’aperçu ne la montre donc pas.

Si le serveur refuse une signature, vérifiez d’abord l’heure de votre poste.

## AWS v4

<<< @/examples/auth/aws.yml

- **Service** et **Région** se devinent quand l’adresse est une adresse AWS habituelle, comme `file.eu-west-3.amazonaws.com`. Écrivez-les pour toute autre adresse. Sans région, `us-east-1` sert.
- **Jeton de session** est fait pour les clés temporaires.
- **Profil du poste** emploie un profil de vos fichiers `~/.aws` au lieu de clés dans la requête. IamApi demande avant de signer avec lui pour un serveur. L’accord est retenu pour cette collection sur ce poste, et vous pouvez [le retirer](/fr/vault/servers#revoir-et-retirer) à tout moment. Les profils qui passent par un rôle, SSO ou un programme ne sont pas pris en charge.

## OAuth 1.0

<<< @/examples/auth/oauth1.yml

La signature peut être HMAC ou RSA avec SHA-1, SHA-256 ou SHA-512, ou bien `PLAINTEXT`. RSA demande une clé privée au format PEM, sans mot de passe, dans un fichier ou en texte au coffre. Les paramètres vont dans l’en-tête, l’adresse ou le corps ; dans le corps, la requête doit être un formulaire, sinon ils vont dans l’en-tête.

IamApi signe avec un jeton que vous avez déjà. Il ne mène pas l’échange en trois étapes qui en donne un.

## Akamai EdgeGrid

<<< @/examples/auth/edgegrid.yml

Ne remplissez **Adresse de base** que s’il faut signer pour une autre adresse que celle de la requête. Les 128 premiers Kio du corps sont signés ; `maxBodySize`, dans le fichier, change cela.

## WSSE

<<< @/examples/auth/wsse.yml

Envoie un `UsernameToken` dans l’en-tête `X-WSSE`, sous la même forme que Bruno.
