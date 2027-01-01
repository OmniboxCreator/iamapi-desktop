---
description: Obtenir un jeton OAuth 2.0 avec les identifiants du client, le navigateur et PKCE, un mot de passe ou le parcours implicite, et savoir quand il est redemandé.
---
# OAuth 2.0

Remplissez le formulaire et envoyez la requête : IamApi demande d’abord le jeton, le garde, et l’ajoute à chaque requête. **Obtenir un jeton** fait la même chose sans envoyer la requête : c’est le meilleur moyen de contrôler la configuration.

## Quel parcours

| **Parcours** | Quand |
|---|---|
| **Identifiants du client** | Un programme en appelle un autre, sans utilisateur |
| **Code d’autorisation** | Une personne se connecte. Le navigateur de votre système s’ouvre |
| **Mot de passe** | Un serveur ancien qui attend le nom et le mot de passe de l’utilisateur |
| **Implicite** | Un ancien parcours. Préférez le code d’autorisation si le serveur l’accepte |

Le parcours par appareil et les demandes signées par une clé du client (`private_key_jwt`) ne sont pas pris en charge.

## Identifiants du client

<<< @/examples/auth/oauth2-client.yml

**Client envoyé dans** choisit entre l’en-tête `Authorization` et le corps de la demande de jeton. Si le serveur répond `invalid_client`, essayez l’autre.

## Code d’autorisation

<<< @/examples/auth/oauth2-code.yml

1. Déclarez l’**Adresse de retour** chez votre fournisseur. Elle doit mener à ce poste : `http://127.0.0.1/callback`, ou `localhost`, en `http` et pas en `https`. L’adresse déclarée pour Postman ne convient pas : ajoutez celle-ci chez votre fournisseur.
2. Choisissez **Obtenir un jeton**. Votre navigateur s’ouvre ; donnez votre accord.
3. Le navigateur revient à IamApi, qui échange le code contre un jeton.

Sans port dans l’adresse de retour, IamApi en prend un libre à chaque fois. Si votre fournisseur veut l’adresse exacte, écrivez un port, comme `http://127.0.0.1:8990/callback`. Aucun relais en ligne ne sert : la réponse ne quitte jamais votre poste.

PKCE est actif, avec `S256`. Le paramètre `state` a toujours une part aléatoire, vérifiée au retour. IamApi attend le navigateur cinq minutes.

## Combien de temps vit le jeton

- Il reste en mémoire jusqu’à la fermeture d’IamApi, et n’est jamais écrit sur le disque.
- Il y en a un par configuration et par environnement : un jeton de recette ne part jamais en production.
- Quand il expire, IamApi en demande un nouveau à l’envoi suivant. Pour un parcours avec navigateur, cela veut dire un nouvel accord. Pour employer plutôt le jeton de renouvellement, ajoutez `settings.autoRefreshToken: true` au fichier.
- **Effacer le jeton** force une nouvelle demande.

## Champs à écrire dans le fichier

Ceux-ci fonctionnent, mais n’ont pas encore de formulaire. Ouvrez la recherche (<kbd>Ctrl</kbd> <kbd>K</kbd>) et choisissez **Ouvrir le texte** :

| Champ | Effet |
|---|---|
| `tokenConfig.source: id_token` | Envoie l’`id_token` au lieu du jeton d’accès. Ajoutez `openid` à la portée |
| `settings.autoRefreshToken: true` | Renouvelle un jeton expiré avec le jeton de renouvellement, si le serveur en a donné un |
| `refreshTokenUrl` | Une autre adresse pour renouveler le jeton |
| `additionalParameters.authorizationRequest`, `.accessTokenRequest`, `.refreshTokenRequest` | Listes de `{ name, value, placement }`, pour `audience` ou `resource` par exemple. `placement` vaut `query` pour l’autorisation, et `body`, `query` ou `header` pour le jeton ; sans lui, un en-tête |
| `settings.autoFetchToken: false` | Ne demande jamais de jeton à l’envoi : obtenez-le à la main |

## En cas d’échec

L’erreur nomme la raison donnée par le serveur. [Dépannage](/fr/help/troubleshooting#oauth-2-0) donne les plus courantes.
