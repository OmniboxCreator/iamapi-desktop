---
description: Coller une commande curl prise dans un terminal, un navigateur ou une documentation, et savoir ce qui en est repris.
---
# Coller une commande curl

Copiez la commande et collez-la dans le champ de l’adresse, ou sur l’accueil. IamApi ouvre une nouvelle requête avec la même méthode, les mêmes en-têtes, le même corps et la même authentification. La requête en cours n’est pas touchée.

<<< @/examples/curl.sh

Les commandes copiées d’un navigateur marchent aussi, que ce soit pour bash, pour `cmd` ou pour PowerShell. Rien n’est exécuté dans la commande : aucun fichier n’est lu, aucune variable ni aucun `$(…)` n’est remplacé.

Sur l’accueil, <kbd>Entrée</kbd> envoie aussi la requête, mais seulement si tout a été repris. Collée dans un champ d’adresse, elle ne part jamais d’elle-même.

## Mots de passe et jetons

Un mot de passe donné avec `-u` et un jeton d’un en-tête `Authorization` vont au [coffre](/fr/vault/vault). La requête ne garde que le nom d’une variable secrète : le fichier peut se partager.

## Ce qui est repris

| Option | Résultat |
|---|---|
| `-X`, `-I`, `-G` | Méthode, ou données passées dans l’adresse |
| `-H`, `-A`, `-e`, `-b nom=valeur` | En-têtes |
| `-d`, `--data-raw`, `--data-binary`, `--data-urlencode`, `--json` | Corps |
| `-F`, `--form-string` | Formulaire multipart, fichiers compris |
| `-T` | Fichier envoyé comme corps |
| `-u` avec `--basic`, `--digest`, `--ntlm` ou `--negotiate` | Authentification |
| `--oauth2-bearer`, `--aws-sigv4` | Authentification |
| `--url-query` | Paramètres |
| `-L`, `--max-redirs`, `-m` | Redirections et délai |
| `-k` | Certificat non contrôlé, pour ce serveur et sur ce poste seulement |

Comme dans curl, les redirections ne sont pas suivies si la commande n’a pas `-L`.

## Ce qui ne l’est pas

Le bandeau **Non repris de la commande curl :** nomme chaque option sans équivalent. Les plus courantes :

- `-x` (proxy) : une requête ne porte pas le sien. Écrivez-le dans [les réglages ou dans la collection](/fr/network/proxy).
- `--cert`, `--key`, `--cacert` : ajoutez-les dans [les certificats](/fr/network/certificates).
- `--http1.1`, `--http3` et semblables : la version se choisit avec le serveur. `--http2` est accepté sans remarque.
- `-b fichier`, `-K fichier` et `-H @fichier` : les fichiers ne sont pas lus.
- Plusieurs adresses, `--next`, ou une seconde commande : seule la première requête est reprise.
- Les accolades et les crochets que curl développe en plusieurs adresses : gardés comme du texte.

Il n’y a pas d’export vers curl dans cette version.
