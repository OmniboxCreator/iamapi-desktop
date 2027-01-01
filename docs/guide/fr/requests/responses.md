---
description: Lire, chercher, copier et enregistrer une réponse, comprendre sa chronologie, et retrouver les précédentes.
---
# Réponses

Le statut, la durée et la taille sont en haut. En dessous, **Corps**, **En-têtes**, **Chronologie** et, si la requête a des scripts ou des tests, **Résultats**.

## Corps

Le JSON et le XML sont mis en forme. Choisissez **Texte brut** pour voir exactement ce qui a été reçu. On peut replier un bloc, chercher (<kbd>Ctrl</kbd> <kbd>F</kbd>), copier, ou **Enregistrer dans un fichier**.

- La recherche ignore la casse et tient compte des accents.
- Un corps de plus de 10 Mo ne s’affiche pas d’office : choisissez **Afficher**, ou enregistrez-le.
- Les images PNG, JPEG, GIF et WebP s’affichent, jusqu’à 10 Mo et 16 millions de pixels.
- **Aperçu** ouvre une page HTML ou une image SVG dans une fenêtre à part, sans script ni réseau. Jusqu’à 1 Mo.

Les secrets sont remplacés par `•••` dans ce qui se montre et se copie, même si le serveur les renvoie sous une autre forme, en Base64 par exemple. Dans **En-têtes**, **Afficher les valeurs masquées** les dévoile. Le fichier fait par **Enregistrer dans un fichier** contient le corps tel que reçu.

## Chronologie

![Le temps passé à chaque étape, le serveur, le protocole et le certificat](/images/timeline-fr.webp)

La **Chronologie** montre la durée de chaque étape : recherche du nom, connexion, proxy, TLS, envoi, attente et téléchargement. En dessous : l’adresse jointe, le proxy et ce qui l’a choisi, la version de HTTP et de TLS, les redirections suivies, et la requête telle qu’elle est partie, avec ses en-têtes.

Une longue **Attente du serveur** veut dire que le serveur est lent, pas votre réseau.

## Plusieurs réponses

Chaque onglet garde sa dernière réponse. **Derniers envois**, sous l’arbre, montre les plus récents de cette session. Cliquez sur l’un d’eux pour le retrouver.

IamApi garde les 20 dernières réponses, et celles des onglets ouverts. Elles sont effacées à la fermeture de l’application : enregistrez celles dont vous avez besoin. La croix à droite du statut (**Effacer la réponse**) en efface une tout de suite, du disque et de la liste.

## Quand il n’y a pas de réponse

Le volet dit à quelle étape l’envoi s’est arrêté, si quelque chose est parti, et que faire. Si la requête a pu atteindre le serveur, IamApi le dit : vérifiez avant de renvoyer un POST.

[Les erreurs les plus courantes](/fr/help/troubleshooting)
