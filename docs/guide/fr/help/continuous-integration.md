---
title: Tests d’API en intégration continue avec GitHub, GitLab, Jenkins ou Azure DevOps
description: Télécharger la commande iamapi-cli dans un pipeline, la vérifier, exécuter une collection avec ses tests et publier un rapport JUnit.
---
# Intégration continue

[La commande](/fr/help/command-line) exécute un dossier ou une collection entière avec ses tests, écrit un rapport JUnit et met la tâche en échec quand un test échoue. Ces exemples exécutent la collection placée à la racine du dépôt. Chacun nomme la version qu’il télécharge : changez le numéro pour en suivre une plus récente.

Dans chacun :

- L’archive est comparée à `SHA256SUMS.txt`, et une différence arrête la tâche.
- Il n’y a pas de coffre à ouvrir. Le secret vient de celui de l’outil, par `--var`, et `--allow-host` dit où il peut aller.
- `--scripts` exécute les scripts et les tests. À employer pour une collection de confiance : qui la modifie peut lire les secrets que vous donnez.
- Le rapport est publié même quand un test échoue.

Il faut un Linux x64 avec glibc 2.28 ou plus récent : Debian 11, Ubuntu 20.04, Red Hat 8 et après. Alpine ne convient pas. La commande a besoin des certificats du système, dans le paquet `ca-certificates` : sans eux, elle n’envoie rien.

## GitHub Actions

<<< @/examples/ci/github.yml

L’action installe seulement `iamapi-cli`, sous Linux x64 et Windows x64. Elle a deux entrées facultatives :

| Entrée | Effet |
|---|---|
| `version` | Une autre version que celle de l’étiquette, écrite `X.Y.Z` |
| `base-url` | L’adresse d’un miroir, qui contient `v<version>/<fichier>` |

## GitLab

<<< @/examples/ci/gitlab.yml

Les tests en échec se lisent dans la demande de fusion et dans l’onglet **Tests** du pipeline.

## Jenkins

<<< @/examples/ci/Jenkinsfile{groovy}

## Azure DevOps

<<< @/examples/ci/azure-pipelines.yml

## Dans un conteneur

Aucune image n’est publiée. Le [`Dockerfile`](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/Dockerfile) du projet construit la vôtre à partir de l’archive, après l’avoir vérifiée. Il n’a besoin de rien d’autre dans le dépôt. Remplacez `X.Y.Z` par la version voulue :

```sh
docker build --tag iamapi-cli --build-arg VERSION=X.Y.Z - < Dockerfile
docker run --rm --user "$(id -u):$(id -g)" --volume "$PWD:/work" iamapi-cli \
  run . --env Staging --scripts --reporter-junit report.xml
```

Sans `--user`, le programme s’exécute avec le compte 1000, qui n’a peut-être pas le droit d’écrire le rapport dans votre dossier. `--build-arg BASE_URL=…` prend l’archive sur un miroir.

## Quand la tâche échoue

Le [code de sortie](/fr/help/command-line#codes-de-sortie) dit pourquoi, et le journal nomme ce qui manque. Les raisons les plus courantes :

- Code 6 : un secret n’a pas de valeur, ou il manque une adresse à `--allow-host`. Le message donne l’option à ajouter.
- Code 4 : le nom après `--env` n’est pas celui d’un fichier d’`environments`.
- Code 1 alors que rien n’a échoué : aucune requête n’a joué, parce qu’une étiquette ou un dossier n’en gardait aucune.
