---
description: Réponses courtes sur le prix, les comptes, la vie privée, l’équipe, Bruno et Postman.
---
# Questions fréquentes

## IamApi est-il gratuit, même au travail ?

Oui. Le code est sous licence MIT, et toutes les fonctions sont gratuites pour un usage personnel ou professionnel. Les dons sont facultatifs.

## Faut-il un compte ou une connexion à Internet ?

Aucun compte. IamApi fonctionne hors ligne : seules les requêtes que vous envoyez ont besoin d’un réseau. Voyez [ce qui passe par le réseau](/fr/help/data#ce-qui-passe-par-le-reseau).

## Comment partager des requêtes avec mon équipe ?

Rangez le dossier de la collection dans Git. Voyez [Travailler avec Git](/fr/collections/git).

## Mes collègues peuvent-ils voir mes mots de passe ?

Non. Les fichiers ne contiennent que le nom des variables secrètes. Chaque personne saisit ses propres valeurs. Voyez [Le coffre](/fr/vault/vault).

## Pourquoi IamApi pose-t-il autant de questions ?

Chaque question protège un secret : un nouveau serveur, un script, un fichier hors de la collection. La plupart ne se posent qu’une fois. Si l’une vous surprend, refusez et regardez ce qui a changé dans la collection.

## Peut-on employer IamApi et Bruno sur le même dossier ?

Oui, avec des collections en YAML. Chaque outil garde ce qu’il ne connaît pas. Voyez [Venir de Bruno](/fr/start/from-bruno).

## Peut-on exécuter toute une collection, ou des tests en intégration continue ?

Oui. Dans l’application, [choisissez **Exécuter…**](/fr/collections/run) dans le menu d’un dossier ou d’une collection. [En intégration continue](/fr/help/continuous-integration), la commande `iamapi-cli` joue les mêmes requêtes et écrit un rapport JUnit.

## Peut-on changer la langue ou le thème ?

Oui, dans **Réglages → Apparence** : français ou anglais, sombre, clair, ou comme le système.

## Peut-on ouvrir plusieurs requêtes à la fois ?

Oui. Un simple clic dans l’arbre réemploie le même onglet ; un double clic, ou une modification de la requête, le garde ouvert. Cela se coupe dans **Réglages → Apparence**.

## Peut-on s’en servir en production ?

C’est une préversion : commencez avec des données de test. Marquez ensuite l’environnement de production avec [**Demander avant d’écrire**](/fr/variables/environments#proteger-des-donnees-reelles).
