---
description: Envoyer un jeton Bearer, un nom et un mot de passe, ou une clé d’API.
---
# Jeton, mot de passe, clé d’API

Ces trois méthodes ajoutent une valeur à la requête. Rien d’autre ne s’échange avec le serveur.

## Jeton Bearer

Envoie `Authorization: Bearer` suivi du jeton. À employer pour un JWT, un jeton d’accès personnel ou tout jeton que vous avez déjà.

<<< @/examples/auth/bearer.yml

Si le jeton vient d’un serveur, laissez IamApi le demander : voyez [OAuth 2.0](/fr/auth/oauth2), ou [un script](/fr/scripts/recipes#demander-un-jeton-avant-la-requete).

## Nom et mot de passe

Authentification HTTP Basic. Envoie les deux, en Base64, avec chaque requête. À employer seulement en `https://`.

<<< @/examples/auth/basic.yml

## Clé d’API

Envoie une valeur sous le nom de votre choix. **Emplacement** décide où : **En-tête**, ou **Adresse** pour un paramètre comme `?api_key=…`. Préférez l’en-tête : les adresses sont souvent écrites dans les journaux des serveurs.

<<< @/examples/auth/api-key.yml

Pour deux clés dans deux en-têtes, passez plutôt par le volet **En-têtes**, avec des variables secrètes.
