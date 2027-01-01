---
title: Importer une collection ou un environnement Postman
description: Ce qu’IamApi reprend d’une collection ou d’un environnement Postman, ce qu’il laisse, et comment lire le rapport.
---
# Importer depuis Postman

IamApi lit les collections aux formats 2.0 et 2.1, les environnements et les variables globales. Il montre d’abord un rapport, et n’écrit rien avant que vous choisissiez **Importer**.

Dans Postman, exportez chaque collection et chaque environnement séparément. L’archive d’un compte entier et les collections au format 1 sont refusées, avec un message qui dit que faire.

## Lire le rapport

| État | Sens |
|---|---|
| **Repris** | Tout a été converti |
| **En partie** | La requête a été créée, avec un manque. La raison est écrite dessous |
| **Non repris** | Rien n’a été créé pour cet élément |

Rien n’est perdu en silence : chaque élément du fichier a sa ligne.

## Ce qui est repris

- Dossiers, requêtes, descriptions, exemples enregistrés (gardés dans les fichiers, pas encore montrés).
- Adresse, paramètres, variables de chemin, en-têtes, corps, lignes désactivées comprises.
- Authentification : Basic, Bearer, clé d’API, OAuth 2.0, Digest, NTLM, AWS v4, OAuth 1.0, Akamai EdgeGrid.
- Variables de la collection, environnements et variables globales. Les variables globales deviennent un environnement.
- Scripts, avec leurs appels `pm.*` traduits. Voyez [Scripts Postman](/fr/postman/scripts).
- Réglages de redirection et d’encodage.

## Où vont les secrets

Les mots de passe, jetons et clés trouvés dans le fichier vont au [coffre](/fr/vault/vault) dès l’import, où qu’ils aient été : authentification, en-têtes, variables, corps ou scripts. La collection ne garde que leurs noms. Le rapport en donne la liste.

Le fichier d’origine les contient encore en clair. Supprimez-le une fois l’import vérifié.

IamApi ne peut pas lire les valeurs du coffre de Postman. `{{vault:cle}}` devient `{{vault_cle}}`, une variable secrète que vous remplissez. Le rapport les nomme.

## Ce qu’il faut vérifier ou refaire

| Dans Postman | Après l’import |
|---|---|
| Fichiers joints | Le chemin vient d’un autre poste : choisissez le fichier de nouveau |
| Requêtes GraphQL | Gardées dans les fichiers, mais elles ne peuvent pas partir |
| Hawk, JWT Bearer, ASAP | Non repris. Le rapport le dit sur chaque requête |
| Contrôle du certificat coupé | De nouveau actif. Coupez-le [pour cette requête, sur ce poste](/fr/network/certificates) |
| Certificats et proxy | Absents du fichier exporté. Ajoutez-les dans les réglages |
| Valeurs générées comme `{{$randomCity}}` | Celles qu’IamApi n’a pas sont nommées dans le rapport |
| Corps d’un GET que Postman n’envoyait pas | Non repris |

## Annuler

**Annuler l’import** retire ce qui a été créé, jusqu’à l’import suivant ou à la fermeture d’IamApi. Les fichiers vont à la corbeille. Ce que vous avez modifié depuis est gardé.

## Importer dans une collection existante

Faites un clic droit sur une collection ou un dossier et choisissez **Importer un fichier ici**. Rien n’est remplacé : un nom déjà pris en donne un autre.

Le plus gros fichier accepté fait 64 Mio, avec 50 000 requêtes et dossiers.
