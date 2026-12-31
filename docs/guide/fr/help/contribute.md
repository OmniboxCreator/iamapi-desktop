---
description: Signaler un problème, corriger cette documentation, traduire ou changer le code d’IamApi, et ce que permet la licence.
---
# Contribuer et licence

IamApi est un logiciel libre. Un rapport de bug clair est déjà une vraie aide. L’anglais et le français sont les bienvenus.

## Signaler ou proposer

- [Signaler un bug ou proposer une fonction](https://github.com/OmniboxCreator/iamapi-desktop/issues/new/choose). Donnez les étapes, la version montrée dans **Réglages → À propos** et votre système.
- [Poser une question](https://github.com/OmniboxCreator/iamapi-desktop/discussions).
- [Signaler un problème de sécurité en privé](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/SECURITY.md), jamais dans un ticket public.

Employez des données fictives. Ne publiez jamais de jeton, de cookie, d’adresse interne ni de vraie collection.

## Corriger cette documentation

Chaque page a un lien vers son fichier sur GitHub. Les pages sont dans `docs/guide`, en anglais à la racine et en français sous `fr`. Modifiez les deux langues.

```sh
cd docs/guide
npm ci
npm run dev
```

Les exemples sont dans `docs/guide/examples` et sont joués par les essais du projet. Avant de proposer un changement, vérifiez depuis la racine du dépôt que les pages correspondent encore au code :

```sh
python3 scripts/docs.py
```

## Changer le code

Le [guide de contribution](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/CONTRIBUTING.md) donne les étapes et les contrôles, et le [README](https://github.com/OmniboxCreator/iamapi-desktop#compiler) explique comment compiler. Discutez d’abord d’un gros changement dans un ticket.

## Soutenir le projet

Les dons par [Ko-fi](https://ko-fi.com/iamapi) ou [GitHub Sponsors](https://github.com/sponsors/OmniboxCreator) sont facultatifs. Ils ne débloquent rien : toutes les fonctions restent gratuites.

## Licence

IamApi est sous [licence MIT](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/LICENSE). Vous pouvez l’employer, le modifier et le partager, au travail aussi, à condition de garder le texte de la licence. Il est fourni sans garantie. Les bibliothèques qu’il contient gardent leurs propres licences.
