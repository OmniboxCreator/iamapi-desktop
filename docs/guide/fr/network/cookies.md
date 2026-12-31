---
description: Comment IamApi reçoit, envoie, montre et oublie les cookies.
---
# Cookies

IamApi fait comme un navigateur : il garde les cookies que posent les serveurs et les renvoie avec les requêtes suivantes. Une requête de connexion suffit donc à ouvrir une session pour les autres.

Appuyez sur <kbd>Ctrl</kbd> <kbd>Maj</kbd> <kbd>C</kbd> pour les voir. On peut y ajouter, modifier ou supprimer un cookie. Les valeurs sont cachées jusqu’à ce que vous demandiez à les voir.

## Règles à connaître

- Chaque collection a ses cookies. Les requêtes sans collection en partagent d’autres.
- Ce sont les mêmes dans tous les environnements de la collection. Le serveur de l’adresse décide lesquels partent.
- Ils restent en mémoire et disparaissent à la fermeture d’IamApi.
- `Domain`, `Path`, `Expires`, `Secure` et `SameSite` sont respectés. `HttpOnly` n’a pas d’effet ici.
- Un en-tête `Cookie` écrit dans la requête les remplace tous pour cet envoi.

## Exemple

1. Envoyez la requête qui ouvre la session. La réponse a un en-tête `Set-Cookie`.
2. Envoyez une autre requête au même serveur. Sa **Chronologie** montre l’en-tête `Cookie`.
3. Pour fermer la session de votre côté, supprimez les cookies du site.

## Dans un script

`bru.cookies` lit et change les cookies de l’adresse de la requête, et `bru.cookies.jar()` ceux de n’importe quelle adresse. Voyez [la référence](/fr/scripts/reference#cookies).

## Limites

Un nom et sa valeur font 4 096 octets au plus, et IamApi garde 180 cookies par site. Si un serveur en pose tant que la requête devient trop lourde, IamApi le dit et propose de les supprimer.
