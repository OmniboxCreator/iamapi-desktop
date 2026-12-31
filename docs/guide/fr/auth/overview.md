---
description: Choisir comment une requête s’identifie, le partager depuis un dossier ou la collection, et trouver la page de chaque méthode.
---
# Choisir une authentification

Ouvrez le volet **Authentification** d’une requête, d’un dossier ou de la collection, et choisissez le type. Mots de passe et jetons vont au [coffre](/fr/vault/vault) ; le fichier ne garde que leur nom.

Réglez-la une fois sur la collection ou un dossier. Une nouvelle requête est **Héritée** : elle prend le niveau le plus proche au-dessus. Le volet dit lequel s’applique et y mène.

- **Héritée** sur un dossier transmet le niveau du dessus.
- **Aucune authentification** arrête l’héritage : rien n’est envoyé. Dans un fichier écrit à la main, l’absence de clé `auth` veut dire la même chose ; écrivez `auth: inherit` pour hériter.
- Une authentification remplace un en-tête `Authorization` écrit à la main.

Par exemple, ce `folder.yml` donne un jeton à toutes les requêtes du dossier :

<<< @/examples/shop/Customers/folder.yml

## Types disponibles

<!-- names: auth -->

| `type` dans le fichier | Nom dans l’application | Page |
|---|---|---|
| `inherit` | **Héritée** | Cette page |
| `none` | **Aucune authentification** | Cette page |
| `bearer` | **Jeton Bearer** | [Méthodes simples](/fr/auth/simple#jeton-bearer) |
| `basic` | **Nom et mot de passe** | [Méthodes simples](/fr/auth/simple#nom-et-mot-de-passe) |
| `apikey` | **Clé d’API** | [Méthodes simples](/fr/auth/simple#cle-d-api) |
| `oauth2` | **OAuth 2.0** | [OAuth 2.0](/fr/auth/oauth2) |
| `digest` | **Digest** | [Digest, NTLM et Kerberos](/fr/auth/digest-ntlm-kerberos#digest) |
| `ntlm` | **NTLM** | [Digest, NTLM et Kerberos](/fr/auth/digest-ntlm-kerberos#ntlm) |
| `negotiate` | **Negotiate (Kerberos)** | [Digest, NTLM et Kerberos](/fr/auth/digest-ntlm-kerberos#negotiate-kerberos). S’écrit `ntlm` avec le domaine `negotiate:` |
| `awsv4` | **AWS v4** | [Signatures](/fr/auth/signatures#aws-v4) |
| `oauth1` | **OAuth 1.0** | [Signatures](/fr/auth/signatures#oauth-1-0) |
| `akamai-edgegrid` | **Akamai EdgeGrid** | [Signatures](/fr/auth/signatures#akamai-edgegrid) |
| `wsse` | **WSSE** | [Signatures](/fr/auth/signatures#wsse) |

Hawk, JWT Bearer et ASAP, que propose Postman, n’existent pas ici. Un JWT peut se fabriquer [dans un script](/fr/scripts/libraries#signer-un-jwt).

Un type qu’IamApi ne connaît pas arrête l’envoi : la requête ne part jamais sans son authentification.

## Après une redirection

Les identifiants ne suivent pas une redirection vers un autre serveur. Pour les transmettre quand même, mettez **Garder l’authentification** sur **Oui** dans les réglages de la requête, et seulement si vous faites confiance aux deux serveurs.
