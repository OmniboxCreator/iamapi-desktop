---
description: Les erreurs les plus courantes d’IamApi, ce qu’elles veulent dire et que faire.
---
# Dépannage

Quand une requête échoue, IamApi dit à quelle étape elle s’est arrêtée, si quelque chose est parti, et que faire. **Copier le détail** donne un texte à envoyer à un collègue : les secrets y sont masqués, mais pas le nom de vos serveurs.

## Pas de connexion

| Message | Que faire |
|---|---|
| Hôte introuvable | Vérifiez le nom dans l’adresse, puis le réseau ou le VPN |
| L’hôte refuse la connexion sur un port | Le serveur n’est pas démarré, ou le port est faux |
| Délai dépassé | L’étape est nommée. Pour un serveur lent, augmentez le **Délai maximal** dans les réglages de la requête |
| L’hôte ne parle pas HTTPS sur ce port | Essayez `http://` |
| Le port attend du TLS | Employez `https://` |
| Le proxy est injoignable | Ouvrez **Réglages → Proxy**. Dans un réseau d’entreprise, vérifiez aussi le VPN |

Un serveur placé dans un conteneur ou dans WSL se joint souvent par une autre adresse que `localhost`. Essayez l’adresse de sa machine.

## Certificat refusé

Le message donne la raison. Une autorité inconnue est le plus souvent celle de votre entreprise : voyez [Certificats](/fr/network/certificates).

## Rien ne part, et il n’y a pas d’erreur

- Une variable n’a pas de valeur : IamApi en attend une.
- Une question est ouverte derrière la fenêtre : un serveur, un fichier ou un proxy à accepter.
- L’environnement est protégé : confirmez l’écriture.

## Les scripts et les tests ne s’exécutent pas

- La case **Exécuter les scripts et tests de « … » jusqu’à la fermeture de l’application** est à cocher de nouveau à chaque ouverture d’IamApi.
- La requête doit être enregistrée dans une collection.
- Après un import Postman, un script dont un appel n’a pas d’équivalent est [gardé en commentaire](/fr/postman/scripts#quand-un-appel-n-a-pas-d-equivalent).
- Un serveur refusé arrête tout l’envoi. Renvoyez pour retrouver la question.

## Le coffre ne s’ouvre pas

- Sous Linux, démarrez ou déverrouillez votre trousseau, puis choisissez **Réessayer le trousseau**. Sans trousseau, IamApi propose une phrase de passe.
- Si la clé n’est plus dans le trousseau, après une réinstallation par exemple, les anciens secrets ne peuvent plus être lus. Sortez `coffre.bin` du [dossier de données](/fr/help/data) et saisissez-les de nouveau.

## OAuth 2.0

| Raison | Que vérifier |
|---|---|
| `invalid_client` | L’identifiant et le secret du client, puis **Client envoyé dans** : essayez l’autre choix |
| `invalid_grant` | Le code ou le mot de passe est faux ou expiré. Obtenez un nouveau jeton |
| `invalid_scope` | Un droit de **Portée** que ce client ne peut pas demander |
| `unauthorized_client`, `unsupported_grant_type` | Ce parcours n’est pas permis à ce client sur le serveur |
| Adresse refusée par le fournisseur | L’**Adresse de retour** doit être la même des deux côtés, port compris |
| Rien n’est revenu du navigateur | Accord non donné en cinq minutes, ou navigateur d’un autre poste |

## 401 avec NTLM ou Kerberos

Employez le nom complet du serveur, pas son adresse IP. Vérifiez l’heure : Kerberos admet un écart de cinq minutes. Sous Linux, lancez `klist` pour voir votre ticket. Voyez [Digest, NTLM et Kerberos](/fr/auth/digest-ntlm-kerberos).

## Un fichier ne se lit pas

Le message donne la ligne. Choisissez **Ouvrir le texte**, corrigez et enregistrez. Après une fusion Git, cherchez les lignes qui commencent par `<<<<<<<`.

## La fenêtre reste vide sous Linux

Fermez-la et relancez avec un autre mode d’affichage, de 1 à 3 :

```sh
iamapi --rendu 2
```

IamApi essaie de lui-même le mode suivant après un démarrage raté.

## IamApi dit qu’il est déjà ouvert

Une seule fenêtre peut employer un dossier de données. Cherchez-la dans la barre des tâches. S’il n’y en a pas, attendez quelques secondes après un arrêt brutal et relancez.

## Signaler un problème

Le fichier `journal.txt` du [dossier de données](/fr/help/data) contient les erreurs de l’application. [Ouvrez un ticket](https://github.com/OmniboxCreator/iamapi-desktop/issues/new/choose) avec les étapes et des données fictives. Pour un problème de sécurité, passez par le [signalement privé](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/SECURITY.md).
