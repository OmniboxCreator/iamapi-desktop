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

- Une requête à la fois : pas d’exécution de collection, ni de fichier de données, ni de programmation dans le temps.
- Pas de serveur factice, de surveillance, ni de documentation générée. Les descriptions et les exemples enregistrés restent dans les fichiers mais ne sont pas montrés.
- Git n’est pas intégré. Gardez votre outil habituel.
- Import depuis Postman et curl seulement. Insomnia, OpenAPI et les anciens fichiers `.bru` de Bruno ne sont pas lus.
- Pas encore de formulaire pour `extends`, le proxy et les certificats d’une collection, et quelques champs OAuth 2.0 : passez par le texte du fichier.

## Scripts

- Quelques fonctions de Bruno [manquent](/fr/scripts/reference#dans-bruno-pas-encore-ici).
- Les valeurs écrites par un script ne s’enregistrent pas dans les fichiers.
- Dates et nombres suivent toujours le format américain.

## Réseaux d’entreprise

Les proxys Windows, les scripts PAC, NTLM, Kerberos et les certificats client sont faits et essayés contre des serveurs montés pour cela. Ils n’ont pas encore fait leurs preuves sur un vrai réseau d’entreprise. Les certificats du magasin de Windows et les cartes à puce ne sont pas pris en charge.

## Secrets

- HashiCorp Vault, OpenBao et 1Password sont lus [par la ligne de commande seulement](/fr/help/command-line). Les autres coffres que nomme le format ne sont pas lus.
- Le coffre ne se partage pas. Il ne s’ouvre sur un autre poste que si une phrase de passe le protège.
- Un proxy de collection, une session ouverte ou un profil AWS, une fois accepté, le reste pour cette collection sur ce poste : il n’y a pas encore d’écran pour le retirer.

## Systèmes

- Windows x64 et Linux x64. Pas de macOS, pas d’ARM.
- Les fichiers ne sont pas signés.
- Sous Linux, seul Ubuntu 24.04 est essayé.
