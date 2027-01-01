---
description: Ce qu’IamApi ne fait pas encore, pour décider avant de migrer.
---
# Limites connues

IamApi est une préversion. Cette page dit ce qui manque, pour que vous ne le découvriez pas au milieu d’une migration. La [feuille de route](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/ROADMAP.md) donne les priorités, sans date.

## Requêtes

- HTTP seulement. Les requêtes GraphQL, gRPC et WebSocket sont gardées dans leurs fichiers mais ne partent pas. Une réponse s’affiche une fois complète : les événements envoyés par un serveur (SSE) ne se montrent pas au fil de leur arrivée.
- Pas de HTTP/3, ni de choix entre HTTP/1.1 et HTTP/2.
- Pas d’export vers curl ou vers un langage de programmation.
- Les réponses ne sont pas gardées après la fermeture de l’application.
- Un corps SPARQL part, mais se modifie dans le texte du fichier.

## Collections

- Pas de programmation dans le temps : vous lancez chaque exécution d’un dossier ou d’une collection, [dans l’application](/fr/collections/run) ou avec [la commande](/fr/help/command-line). 10 000 itérations au plus, 20 en même temps.
- Pas de serveur factice, de surveillance, ni de documentation générée. Les descriptions et les exemples enregistrés restent dans les fichiers mais ne sont pas montrés.
- Git n’est pas intégré. Gardez votre outil habituel.
- Import depuis Postman et curl seulement. Insomnia, OpenAPI et les anciens fichiers `.bru` de Bruno ne sont pas lus.

## Scripts

- Quelques fonctions de Bruno [manquent](/fr/scripts/reference#dans-bruno-pas-encore-ici).
- Les valeurs écrites par un script ne s’enregistrent pas dans les fichiers.
- Dates et nombres suivent toujours le format américain.

## Réseaux d’entreprise

Les proxys Windows, les scripts PAC, NTLM, Kerberos et les certificats client sont essayés sur un domaine Windows de test, où un contrôleur Samba tient lieu de contrôleur Windows. Ils ne sont pas encore essayés sur un vrai réseau d’entreprise. Les certificats du magasin de Windows et les cartes à puce ne sont pas pris en charge.

## Secrets

- HashiCorp Vault, OpenBao et 1Password sont lus [par la ligne de commande seulement](/fr/help/command-line). Les autres coffres que nomme le format ne sont pas lus.
- Le coffre ne se partage pas. Il ne s’ouvre sur un autre poste que si une phrase de passe le protège.

## Systèmes

- Windows x64 et Linux x64. Pas de macOS, pas d’ARM.
- Les fichiers ne sont pas signés.
- Sous Linux, seul Ubuntu 24.04 est essayé.
