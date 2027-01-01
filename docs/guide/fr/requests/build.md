---
description: Écrire l’adresse, les paramètres et les en-têtes d’une requête, et régler son délai, ses redirections et son encodage.
---
# Adresse, paramètres et en-têtes

Choisissez la méthode, tapez l’adresse, appuyez sur <kbd>Ctrl</kbd> <kbd>Entrée</kbd>. La ligne sous l’adresse montre la vraie, variables remplacées : c’est elle qui partira.

Une adresse sans `http://` ni `https://` part en `http://`. Tapez `https://` quand le serveur l’attend.

Le menu propose GET, POST, PUT, PATCH, DELETE, HEAD et OPTIONS. Pour une autre méthode, enregistrez la requête, puis choisissez **Ouvrir le texte** dans la recherche (<kbd>Ctrl</kbd> <kbd>K</kbd>) et changez `method` dans le fichier.

## Paramètres

Le volet **Paramètres** (**Params** quand il est étroit) et la fin de l’adresse sont la même chose. Ajoutez une ligne et `?page=1` apparaît ; changez l’adresse et le tableau suit. Décochez une ligne pour écarter un paramètre sans le perdre.

Pour un paramètre de chemin, écrivez son nom après deux-points : `/customers/:id`. Une ligne apparaît pour `id`.

<<< @/examples/shop/Customers/Read a customer.yml

## En-têtes

Un en-tête s’écrit sur la collection, sur un dossier ou sur la requête. À nom égal, le plus proche l’emporte. Une ligne décochée ne cache pas celle du dessus.

Collez plusieurs lignes d’un coup, `Nom: valeur` ou deux colonnes d’un tableur : chacune devient une ligne. Cela marche dans tous les tableaux.

IamApi ajoute ces en-têtes quand vous ne les écrivez pas :

| En-tête | Valeur |
|---|---|
| `Host` | Le serveur de l’adresse. Part toujours |
| `User-Agent` | `IamApi/` et la version |
| `Accept` | `application/json, text/plain, */*` |
| `Accept-Encoding` | `gzip, deflate, br, zstd` |
| `Content-Type` | Le type du corps, s’il y en a un |
| `Content-Length` | La taille du corps |

Pour en retirer un, décochez-le sous **En-têtes automatiques** dans le volet **Réglages** de la requête, de son dossier ou de la collection. Cette liste n’est pas dans les réglages de l’application (<kbd>Ctrl</kbd> <kbd>,</kbd>). L’[authentification](/fr/auth/overview) remplace un en-tête `Authorization` écrit à la main.

## Réglages d’une requête

| Réglage | Si vous ne changez rien |
|---|---|
| **Délai maximal** | 30 000 ms. `0` pour ne pas limiter |
| **Suivre les redirections** | **Oui** |
| **Redirections au plus** | 5 |
| **Encoder l’adresse** | **Oui**. Espaces et accents deviennent `%20`, `%C3%A9`. Ce qui est déjà encodé ne change pas |
| **Garder l’authentification** | **Non**. Après une redirection vers un autre serveur, vos identifiants ne suivent pas |
| **Certificat du serveur** | **Contrôlé**. Voyez [Certificats](/fr/network/certificates) |

Une requête prend les réglages de son dossier, puis de sa collection, puis ceux de l’application. Changez-les là où ils servent au plus grand nombre.

Avec **Encoder l’adresse** sur **Non**, l’adresse part telle quelle. Une espace arrête alors l’envoi, car elle couperait la requête.

## Ce qui ne marche pas

- Seules les requêtes HTTP peuvent partir. Les fichiers GraphQL, gRPC et WebSocket sont gardés, pas envoyés. Une demande GraphQL peut tout de même partir comme un corps JSON avec `query` et `variables`.
- HTTP/2 ou HTTP/1.1 se choisit avec le serveur. On ne peut pas imposer l’un des deux, et HTTP/3 n’est pas pris en charge.
