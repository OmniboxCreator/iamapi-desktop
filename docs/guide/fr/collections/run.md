---
title: Exécuter un dossier ou une collection d’API
description: Exécuter toutes les requêtes d’un dossier ou d’une collection, dans l’ordre, avec des données, des tests et des délais, lire le bilan et enregistrer un rapport.
---
# Exécuter un dossier ou une collection

Dans l’arbre, clic droit sur un dossier ou sur la collection, puis **Exécuter…**. Son volet **Exécuter** s’ouvre à côté du bilan. <kbd>Ctrl</kbd> <kbd>Entrée</kbd> lance, <kbd>Échap</kbd> arrête.

![À gauche les requêtes à exécuter, à droite le bilan avec un échec](/images/run-fr.webp)

Pour exécuter la même chose depuis un terminal ou un serveur, employez [la commande](/fr/help/command-line).

## Choisir ce qui joue, et dans quel ordre

Les requêtes jouent dans l’ordre de l’arbre, sous-dossiers compris.

- Décochez une requête pour l’écarter. La case au-dessus de la liste les coche ou les décoche toutes.
- Glissez une requête, ou <kbd>Alt</kbd> et une flèche, pour la déplacer. L’ordre ne change qu’ici. **Remettre l’ordre de l’arbre** y revient.
- Les pages et les scripts qui ne sont pas des requêtes ne s’envoient pas. Une ligne sous la liste les nomme.

Les changements pas encore enregistrés servent aussi : ce que vous voyez est ce qui joue.

## Options

Repliée, la ligne **Options** résume ce que vous avez changé.

| Option | Effet |
|---|---|
| **Itérations** | Joue le tout plusieurs fois, 10 000 au plus |
| **Fichier de données** | Joue le tout une fois par ligne, voir plus bas |
| **Avec une de ces étiquettes**, **Sans ces étiquettes** | Garde ou écarte des requêtes par étiquette. Écarter l’emporte |
| **Seulement les requêtes qui ont des tests** | Écarte les autres |
| **Scripts et tests** | L’[accord](/fr/scripts/running#autoriser-les-scripts-d-une-collection) de cette collection. Sans lui, les requêtes partent mais rien n’est testé, et un bandeau le dit |
| **S’arrêter au premier échec** | Les requêtes qui restent sont comptées comme pas jouées |
| **Compter un statut de 400 ou plus comme un échec** | Sinon, une réponse en erreur sans test donne seulement un avertissement |
| **Délai entre deux requêtes** | En millisecondes, même d’une itération à l’autre |
| **Itérations de front** | 20 au plus en même temps |

Les étiquettes se posent dans le volet **Réglages** d’une requête ou d’un dossier. Celles d’un dossier valent pour tout ce qu’il contient.

## Répéter avec un fichier de données

Choisissez un fichier `.csv`, ou un fichier `.json` qui contient une liste d’objets. Chaque ligne fait une itération, chaque colonne une variable :

<<< @/examples/series/customers.csv

Ici, `{{id}}` vaut `42`, puis la valeur suivante. Un script lit la ligne entière avec `bru.runner.iterationData` :

<<< @/examples/series/look-up.yml

Les premières lignes se voient avant de lancer :

![Les options d’une série, avec un fichier de données et ses premières lignes](/images/run-data-fr.webp)

Une colonne dont le nom parle, comme `password`, ou qui remplit une variable secrète, reste cachée là, dans le bilan et dans les rapports.

- Le séparateur est une virgule, un point-virgule ou une tabulation. Le texte doit être en UTF-8.
- Les valeurs d’un fichier CSV sont des textes. Celles d’un fichier JSON gardent leur type.
- Une ligne trop courte, ou une colonne sans nom, est refusée avant tout envoi, avec son numéro de ligne.
- 16 Mio et 10 000 lignes au plus. Le fichier est lu quand vous le choisissez : choisissez-le de nouveau après un changement.

## Cookies et variables

Une série part à neuf, sans les cookies ni les variables de scripts des requêtes envoyées à la main, et n’en laisse aucun. Ce qui passe ici passe donc aussi avec la commande. Seuls les jetons OAuth 2.0 que vous avez déjà resservent.

Dans une série, cookies et variables passent d’une requête à la suivante, et d’une itération à la suivante. Avec plusieurs itérations de front, chacune part sans aucun.

Un script peut changer la suite : `bru.runner.setNextRequest('Customers/Create a customer')` saute à une requête par son chemin ou son nom, `setNextRequest(null)` finit l’itération, `bru.runner.skipRequest()` saute la requête et `bru.runner.stopExecution()` finit la série. Demander une requête qui n’est pas dans la série est un échec.

## Les questions pendant une série

Ce sont celles d’un envoi : un [nouveau serveur](/fr/vault/servers) pour un secret ou pour un script, une clé du `.env`. Chacune se pose une fois pour toute la série. Si vous refusez, la série s’arrête et plus rien ne part. Un [proxy écrit par la collection](/fr/network/proxy#le-proxy-d-une-collection) l’arrête aussi, tant que vous ne l’avez pas accepté en envoyant une de ses requêtes seule.

Dans un [environnement protégé](/fr/variables/environments#proteger-des-donnees-reelles), une seule question au départ cite les requêtes qui écrivent. Si un script ou un fichier changé en envoie ensuite une ailleurs, ou ajoute une autre écriture, IamApi redemande, une fois par serveur.

Une variable `{{?nom}}` se demande une fois.

## Lire le bilan

Chaque requête finie a sa ligne, et un échec dit pourquoi sur la sienne. **Échecs** ne montre que ceux-là. « Non vérifiées » montre les réponses de statut 400 ou plus qu’aucun test ne vérifie : elles ne font pas échouer la série, mais mieux vaut le savoir.

Cliquez une ligne pour lire sa réponse, ses en-têtes, sa chronologie et ses tests. **Retour à la liste** ramène au même endroit. **Relancer** joue ce que le volet montre maintenant.

La série réussit si au moins une requête a réussi et qu’aucune n’a échoué. Une série où rien n’a joué n’est pas une réussite.

Les réponses sont gardées jusqu’à la série suivante ou la fermeture de l’onglet, 256 Mio en tout. Au-delà, une ligne garde son statut et ses tests, mais pas sa réponse.

## Enregistrer un rapport

**Rapport…** enregistre le bilan :

- **HTML** : une page à ouvrir dans un navigateur, sans aucun réseau.
- **JUnit** : le format que lisent les outils d’intégration continue.
- **JSON** : pour vos propres programmes.

Un rapport contient les adresses, les statuts, les durées, les tests et les erreurs, secrets connus masqués. **Joindre les en-têtes et les corps, secrets connus masqués** ajoute le reste, coupé au-delà de 64 Kio.

::: warning Avant de partager un rapport détaillé
Une réponse peut contenir une valeur que rien ne déclare secrète, comme un jeton que le serveur vient de créer. Relisez d’abord le rapport.
:::

## Ce qui ne joue pas

- Les requêtes GraphQL, gRPC et WebSocket échouent en disant pourquoi. IamApi [ne les envoie pas encore](/fr/help/limits).
- Il n’y a pas de planification. Employez la commande dans un [outil d’intégration continue](/fr/help/continuous-integration).
- Si vous fermez l’onglet, la série s’arrête et son bilan disparaît. Enregistrez d’abord le rapport.
