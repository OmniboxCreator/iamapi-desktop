---
title: Partager une collection d’API avec Git
description: Partager une collection par Git - que valider, comment les secrets restent dehors, conflits, clones et scripts changés.
---
# Travailler avec Git

Rangez la collection dans un dépôt, à côté du code de l’API, et validez-la comme n’importe quel fichier. IamApi ne lance pas Git à votre place : gardez votre outil habituel.

## Que valider

| Fichier | À valider ? |
|---|---|
| `opencollection.yml`, `folder.yml`, requêtes, `environments/*.yml` | Oui |
| `iamapi.json` | Oui. IamApi le crée avec la collection, ou plus tard si elle a été faite ailleurs. Il contient un identifiant, pas un secret |
| `.gitignore` | Oui. IamApi y met `.env` quand il crée la collection, et au premier secret d’une collection faite ailleurs |
| `.env`, `node_modules` | Non. Ajoutez vous-même `node_modules` à votre `.gitignore` |

Une variable secrète est écrite avec son nom seul. La valeur reste dans [le coffre](/fr/vault/vault) de chaque poste :

<<< @/examples/shop/environments/Local.yml

IamApi refuse d’enregistrer un mot de passe tapé en clair dans un champ d’authentification. Une variable ordinaire ou un corps s’enregistre tel que vous l’avez écrit : lisez les différences avant de partager, surtout après un import.

## Quand un collègue ouvre la collection

Il suffit de choisir **Ouvrir un dossier**, de prendre un environnement et d’envoyer. Les variables secrètes n’ont pas encore de valeur sur ce nouveau poste : IamApi demande chacune, et la garde dans le coffre de ce poste.

## Quand des fichiers changent

IamApi surveille le dossier. Après un `git pull` ou un changement de branche, l’arbre et les onglets ouverts se mettent à jour d’eux-mêmes.

Si un fichier a changé sur le disque pendant que vous le modifiiez, un bandeau le dit. Rien n’est écrasé :

- **Comparer** montre les deux versions ;
- **Garder ma version** remplace celle du disque au prochain enregistrement ;
- **Prendre celle du disque** abandonne vos modifications.

Si un script que vous aviez autorisé a été changé par le `git pull`, IamApi nomme les fichiers et demande avant de le rejouer.

Sous Linux, les changements faits par un autre poste sur un partage réseau ne sont pas annoncés. Fermez puis rouvrez la collection pour les voir.

## Deux copies du même dépôt

Si vous ouvrez un second clone, une copie ou une autre branche dans un dossier à part, IamApi voit deux fois le même `iamapi.json`. Il garde les secrets fermés dans le nouveau dossier et demande :

- **Les deux partagent leurs secrets**, pour deux clones ou deux branches du même projet ;
- **C’est une copie, à part**, qui reçoit sa propre identité et aucun secret. `iamapi.json` change ;
- **Je l’ai déplacée depuis**, proposé quand le premier dossier ne se lit plus : déplacé, renommé ou débranché.

Tout le reste fonctionne en attendant votre réponse.
