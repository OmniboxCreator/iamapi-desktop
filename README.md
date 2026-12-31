# IamApi

![IamApi · Local-first HTTP client](.github/banner.svg)

[![Preview](https://img.shields.io/github/v/release/OmniboxCreator/iamapi-desktop?include_prereleases&label=preview)](https://github.com/OmniboxCreator/iamapi-desktop/releases)
[![Downloads](https://img.shields.io/github/downloads/OmniboxCreator/iamapi-desktop/total)](https://github.com/OmniboxCreator/iamapi-desktop/releases)
[![MIT](https://img.shields.io/github/license/OmniboxCreator/iamapi-desktop)](LICENSE)
[![Desktop release](https://github.com/OmniboxCreator/iamapi-desktop/actions/workflows/windows.yml/badge.svg?branch=main)](https://github.com/OmniboxCreator/iamapi-desktop/actions/workflows/windows.yml)

[Roadmap · Feuille de route](ROADMAP.md) · [Discussions](https://github.com/OmniboxCreator/iamapi-desktop/discussions) · [Contributing · Contribuer](CONTRIBUTING.md) · [Security · Sécurité](SECURITY.md) · [Changelog](CHANGELOG.md)

[Français](#français) · [Website](https://omniboxcreator.github.io/iamapi-desktop/en.html) · [Site français](https://omniboxcreator.github.io/iamapi-desktop/) · [Ko-fi](https://ko-fi.com/iamapi) · [GitHub Sponsors](https://github.com/sponsors/OmniboxCreator)

**Share requests. Keep credentials on your machine.**

IamApi is an open-source desktop HTTP client. Paste a cURL command, inspect the response and save the request as YAML alongside your API code. No IamApi account or cloud sync required.

**[Download for Windows x64 · v0.3.0 (.exe)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.3.0/IamApi-0.3.0-windows-x64.exe)** · [Release notes & SHA-256](https://github.com/OmniboxCreator/iamapi-desktop/releases/tag/v0.3.0)

[Ubuntu 24.04 x64 (.deb)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.3.0/IamApi-0.3.0-linux-x64.deb) · [Linux x64 (.tar.gz)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.3.0/IamApi-0.3.0-linux-x64.tar.gz) · [Installation · Scoop · WinGet](docs/install.md)

> Unsigned preview · WebView2 on Windows · Use test data.

[60-second demo](https://omniboxcreator.github.io/iamapi-desktop/en.html#demo) · [Postman, Bruno, Insomnia](https://omniboxcreator.github.io/iamapi-desktop/migration-en.html) · [Enterprise deployment](https://omniboxcreator.github.io/iamapi-desktop/enterprise-en.html)

Choose **Explore IamApi** on the empty home screen to import three examples offline. Check for new versions manually in **Settings → About**.

![Creating a customer in staging and inspecting the 201 Created response · demo data, French interface](site/images/request.png)

Save a request in a collection, then choose **Tests → Add assertion**. If you expect HTTP 200, keep `res.status`, `eq` and `200`. Review all scripts in the collection. To run the assertion, select **Run scripts and tests in “…” for this session**. Send the request and open **Results**.

### From a one-off request to a code review

A POST fails in staging. Save the case in your collection and include the YAML file in the same Git commit as the fix. A teammate can review the change, open the folder and replay the request with their own credentials.

- **Bring your collections** — Open a Bruno OpenCollection YAML folder or import a Postman collection. The report shows which requests converted, which lost features and which were skipped. Legacy .bru files are unsupported.
- **Keep credentials out of Git** — Store sensitive values in the local vault and reference variables in requests. Review files before sharing them, especially after an import.
- **Trace what changed** — Switch from local to staging without duplicating requests. Read the outgoing body beside the JSON response, then inspect headers and the network timeline.
- **Check the target before writing** — Mark an environment as sensitive. Before a production POST, a confirmation gives you time to check the destination and cancel.

Our goal is to keep everyday work offline, from preparing requests to reviewing files. Sending a request still requires access to the target network. Teams can inspect and adapt the MIT-licensed code in-house.

<details>
<summary>Start with a URL or a cURL command · Production confirmation · demo in French</summary>

![Start with a URL or a cURL command](site/images/main-eng.png)

![Production confirmation · demo in French](site/images/confirmation-production.png)

</details>

### Coming in the next preview

Version 0.4.0 is in preparation. These features are in the source code but not in the 0.3.0 downloads. [Build from source](#build-from-source) to try them with test data.

- **Let a script fetch the token** — A script can request a token, keep it in memory until the app closes and add it to your request. With `bru.runRequest` it can also run another request from the same collection.
- **Approve every server** — Scripts can read the secrets of their collection but only contact servers you have accepted. One refusal stops the whole send. Review or revoke accepted servers at any time.
- **Notice changes from Git** — If a script changed outside the app, after a `git pull` for example, IamApi asks before running it again. In a protected environment you also confirm each write a script sends.
- **Keep your Postman scripts** — Import translates the supported `pm.*` calls. Secrets of the Postman vault become secret variables, kept in the local vault. A `pm.visualizer` page opens in its own isolated window. A call without an equivalent keeps the script as a comment, and the report names what to adapt. Secret values found in scripts move to the vault.

### Roadmap

Development priorities, with no guaranteed release dates.

1. **Enterprise networks · in progress** — Validate Windows proxies, NTLM and Kerberos on real networks and expand client certificate testing.
2. **Testing and CI** — Run collections against CSV or JSON data. Replay those scenarios from the command line and generate reports.
3. **Documentation and protocols** — Expand imports and exports, generate documentation and add GraphQL, SSE, WebSocket, SOAP and gRPC support.
4. **Team workflows** — Bring Git operations into the app, organize multiple workspaces and refresh collections from OpenAPI while preserving local edits.

### [Support IamApi](SUPPORT.md)

A reproducible issue, a patch or a voluntary donation helps development. Remove private data from examples before sharing.

## Build from source

Install Rust 1.99 or later, Node.js 24 and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform. From the repository root run

```sh
cd app
npm ci
npm run check
npm test
npm run tauri build -- --no-bundle
```

For the browser demo use `npm run dev` in `app/`. It uses a simulated backend. To test the Rust workspace run `bash scripts/corpus && cargo test --workspace` from the repository root.

## Français

**Partagez vos requêtes. Gardez vos secrets sur votre poste.**

IamApi est un client HTTP de bureau libre. Collez une commande cURL, inspectez la réponse et gardez la requête dans un dossier YAML à côté du code de votre API. Aucun compte IamApi ni synchronisation cloud obligatoire.

**[Télécharger pour Windows x64 · v0.3.0 (.exe)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.3.0/IamApi-0.3.0-windows-x64.exe)** · [Notes de version et SHA-256](https://github.com/OmniboxCreator/iamapi-desktop/releases/tag/v0.3.0)

[Ubuntu 24.04 x64 (.deb)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.3.0/IamApi-0.3.0-linux-x64.deb) · [Linux x64 (.tar.gz)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.3.0/IamApi-0.3.0-linux-x64.tar.gz) · [Installation · Scoop · WinGet](docs/install.md)

> Préversion non signée · WebView2 sous Windows · Utilisez des données de test.

[Démo en 60 secondes](https://omniboxcreator.github.io/iamapi-desktop/index.html#demo) · [Postman, Bruno, Insomnia](https://omniboxcreator.github.io/iamapi-desktop/migration.html) · [Déploiement en entreprise](https://omniboxcreator.github.io/iamapi-desktop/enterprise.html)

Depuis l’accueil vide, sélectionnez **Découvrir IamApi** pour importer trois exemples hors ligne. Dans **Réglages → À propos**, vous pouvez vérifier les nouvelles versions sur demande.

![Création d’un client en recette et réponse 201 Created · données de démonstration](site/images/request.png)

Enregistrez une requête dans une collection. Dans **Tests → Ajouter une assertion**, gardez `res.status`, `eq` et `200` si la requête doit renvoyer le statut HTTP 200. Relisez tous les scripts de la collection. Pour exécuter l’assertion, cochez **Exécuter les scripts et tests de « … » pour cette session**. Envoyez la requête et ouvrez **Résultats**.

### Une requête qui se partage en revue de code

Un POST échoue en recette. Vous ajoutez le cas à la collection et joignez le fichier YAML au correctif Git. Votre collègue relit le changement, ouvre le dossier et rejoue la requête avec ses propres identifiants.

- **Reprenez vos collections** — Ouvrez un dossier Bruno au format OpenCollection YAML ou importez une collection Postman. Le rapport distingue les requêtes converties, celles à revoir et celles qui ont été ignorées. Le format historique .bru est exclu.
- **Séparez les accès du code** — Placez les valeurs sensibles dans le coffre local et utilisez des variables dans les requêtes. Vérifiez le contenu des fichiers avant chaque partage, surtout après un import.
- **Retrouvez ce qui a changé** — Passez du local à la recette sans dupliquer la requête. Comparez le corps envoyé et le JSON reçu, puis consultez les en-têtes et la chronologie réseau.
- **Vérifiez la cible avant d’écrire** — Marquez un environnement comme sensible. Avant un POST en production, une confirmation vous laisse le temps de vérifier la destination et d’annuler.

Notre objectif est de garder le travail quotidien possible hors ligne, de la préparation des requêtes à la revue des fichiers. Les appels à une API nécessitent bien sûr un accès à son réseau. Le code sous licence MIT peut être inspecté et adapté en interne.

<details>
<summary>Première requête depuis une adresse ou une commande cURL · Confirmation avant un envoi en production · démonstration</summary>

![Première requête depuis une adresse ou une commande cURL](site/images/main.png)

![Confirmation avant un envoi en production · démonstration](site/images/confirmation-production.png)

</details>

### Dans la prochaine préversion

La version 0.4.0 est en préparation. Ces fonctions sont dans le code source, mais pas dans les téléchargements 0.3.0. [Compilez l’application](#compiler) pour les essayer avec des données de test.

- **Laissez un script demander le jeton** — Un script peut demander un jeton, le garder en mémoire jusqu’à la fermeture de l’application et l’ajouter à votre requête. Avec `bru.runRequest`, il peut aussi jouer une autre requête de la collection.
- **Acceptez chaque serveur** — Les scripts peuvent lire les secrets de leur collection, mais ne contactent que les serveurs que vous avez acceptés. Un seul refus arrête tout l’envoi. Consultez ou retirez ces accords à tout moment.
- **Repérez ce que Git a changé** — Si un script a changé hors de l’application, après un `git pull` par exemple, IamApi vous demande avant de le rejouer. Dans un environnement protégé, vous confirmez aussi chaque écriture envoyée par un script.
- **Gardez vos scripts Postman** — L’import traduit les appels `pm.*` pris en charge. Les secrets du coffre de Postman deviennent des variables secrètes, rangées au coffre local. Une page `pm.visualizer` s’ouvre dans sa propre fenêtre isolée. Un appel sans équivalent laisse le script en commentaire, et le rapport nomme ce qu’il faut adapter. Les valeurs secrètes trouvées dans les scripts vont au coffre.

### Feuille de route

Priorités de développement, sans date de livraison garantie.

1. **Réseaux d’entreprise · en cours** — Valider les proxys Windows, NTLM et Kerberos en conditions réelles et approfondir les tests de certificats clients.
2. **Tests et intégration continue** — Exécuter des collections sur des données CSV ou JSON. Rejouer ces scénarios en ligne de commande et produire des rapports.
3. **Documentation et protocoles** — Élargir les imports et exports, générer de la documentation et prendre en charge GraphQL, SSE, WebSocket, SOAP et gRPC.
4. **Travail en équipe** — Intégrer les opérations Git dans l’application, organiser plusieurs espaces de travail et mettre à jour les collections depuis OpenAPI en préservant les adaptations locales.

### [Soutenir IamApi](SUPPORT.md)

Un rapport de bug reproductible, une contribution au code ou un don volontaire aide le projet à avancer. Pensez à retirer les données privées de vos exemples.

### Compiler

Installez Rust 1.99 ou plus récent, Node.js 24 et les [prérequis Tauri 2](https://v2.tauri.app/start/prerequisites/). Suivez les [commandes de compilation](#build-from-source). La démo navigateur simule les réponses.

## License / Licence

[MIT](LICENSE). Third-party components retain their own licenses. Voir aussi les licences dans `vendor/`.

<!-- sponsors -->
<!-- /sponsors -->
