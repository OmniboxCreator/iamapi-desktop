# IamApi

![IamApi · Free, local API client](.github/banner.svg)

[![Preview](https://img.shields.io/github/v/release/OmniboxCreator/iamapi-desktop?include_prereleases&label=preview)](https://github.com/OmniboxCreator/iamapi-desktop/releases)
[![Downloads](https://img.shields.io/github/downloads/OmniboxCreator/iamapi-desktop/total)](https://github.com/OmniboxCreator/iamapi-desktop/releases)
[![MIT](https://img.shields.io/github/license/OmniboxCreator/iamapi-desktop)](LICENSE)
[![Desktop release](https://github.com/OmniboxCreator/iamapi-desktop/actions/workflows/windows.yml/badge.svg?branch=main)](https://github.com/OmniboxCreator/iamapi-desktop/actions/workflows/windows.yml)

[Website](https://omniboxcreator.github.io/iamapi-desktop/en.html) · [Documentation](https://omniboxcreator.github.io/iamapi-desktop/docs/) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md) · [Discussions](https://github.com/OmniboxCreator/iamapi-desktop/discussions) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · **[Français](#français)**

**The API client that asks before a secret goes somewhere else.**

Send HTTP requests, script them, run whole collections and their tests, and keep everything as readable YAML files next to your code. Free and open source, for Windows and Linux. No account, no telemetry, no paid tier.

**[Download for Windows x64 · v0.5.0 (.exe)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.5.0/IamApi-0.5.0-windows-x64.exe)** · [Ubuntu 24.04 x64 (.deb)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.5.0/IamApi-0.5.0-linux-x64.deb) · [Linux x64 (.tar.gz)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.5.0/IamApi-0.5.0-linux-x64.tar.gz)

[Release notes & SHA-256](https://github.com/OmniboxCreator/iamapi-desktop/releases/tag/v0.5.0) · [Installation · Scoop · WinGet](docs/install.md#english)

> Unsigned preview · WebView2 on Windows · Use test data.

![A POST request with its JSON body on the left and the 201 Created response on the right · demo data](site/images/request-en.webp)

### Why IamApi

- **Your secrets only reach servers you know.** They stay in an encrypted vault on your computer, and the collection keeps only their names. If an address changes, after a `git pull` for example, IamApi stops and asks. Scripts follow the same rule, server by server. Three cases pass without a question: the first server of a collection, a new secret going to a server the collection already uses, and your own computer.
- **A Git diff your colleagues can read.** One request is one YAML file. IamApi rewrites only what you changed and keeps your comments. It uses OpenCollection YAML, like Bruno: the same folder opens in both.
- **Your Postman work comes along, scripts included.** Supported `pm.*` calls are translated and secret values go to the vault. A report lists what is taken in full, in part or left out, and you can undo the last import until you close the app.
- **Production looks like production.** In a protected environment the window changes color, and every request that writes shows its real address and waits for your answer.

<details>
<summary>Screenshots: a script and its tests, the timeline, a write to production</summary>

![A script that requests a token, three passed checks and the script console](site/images/scripts-en.webp)

![Timeline of a request, from DNS to download, with the headers sent](site/images/timeline-en.webp)

![The question asked before a write to production](site/images/production-en.webp)

</details>

### What is in the download

| | |
|---|---|
| **Requests** | HTTP/1.1 and HTTP/2, the seven usual methods. JSON, XML, text, form, multipart, files. cURL paste. |
| **Authentication** | Bearer, Basic, API key, Digest, OAuth 2.0 with PKCE, OAuth 1.0, AWS v4, WSSE, Akamai EdgeGrid, NTLM, Kerberos. |
| **Company networks** | System proxy, PAC script and, on Windows, automatic detection. Client certificates, added authorities, open Windows session. Checked on a Windows test domain, not on a real company network yet. |
| **Secrets** | Encrypted vault, with its key in the system keyring or behind a passphrase. `.env` keys with your approval. |
| **Scripts and tests** | `bru.*` API, 28 operators without code, requests sent by scripts, script console, `bru.visualize` pages. Off until you allow them for a collection. |
| **Whole collections** | Run a folder or a collection in order, with tags, delays, CSV or JSON data and parallel iterations. HTML, JUnit and JSON reports. |
| **Command line** | `iamapi-cli`, a separate download for terminals and [continuous integration](https://omniboxcreator.github.io/iamapi-desktop/docs/help/continuous-integration.html). |
| **Responses** | Formatted or raw, search, isolated HTML preview, step-by-step timeline, exact save. |
| **Everyday use** | Environments, cookies, keyboard shortcuts, search everywhere, dark and light themes, English and French. |

### How it compares

Pick another tool today if you need GraphQL, gRPC or WebSocket. Pick IamApi if your requests carry real credentials, cross a company network or get reviewed in Git.

| | IamApi | Postman | Bruno | Insomnia | Yaak |
|---|---|---|---|---|---|
| **Price at work** | Free, all features | Free plan for 1 user. [Solo $9, Team $19](https://www.postman.com/pricing/) per user a month | Free edition. [Pro from $6](https://www.usebruno.com/pricing) per user a month | Free plan. [Pro $12](https://insomnia.rest/pricing) per user a month | License required, [from $79 a year](https://yaak.app/pricing) |
| **Account** | None | [Needed for workspaces](https://learning.postman.com/docs/getting-started/basics/using-api-client/), not for single requests | [None](https://docs.usebruno.com/introduction/getting-started) | [Needed for most features](https://github.com/Kong/insomnia), not for the Scratch Pad | [None](https://yaak.app/docs/getting-started/security-and-privacy) to use the app |
| **Usage statistics** | None | See its [privacy policy](https://privacy.postman.com/policies/) | [On by default](https://docs.usebruno.com/get-started/configure/settings), can be turned off | [Can be turned off](https://developer.konghq.com/insomnia/collected-data/) | [None](https://yaak.app/docs/getting-started/security-and-privacy) |
| **Files in your Git repository** | Yes, YAML | [Yes](https://learning.postman.com/docs/use/native-git/overview) | [Yes](https://docs.usebruno.com/opencollection-yaml/overview), same YAML format | [Yes](https://insomnia.rest/pricing), free for up to 3 users | [Yes](https://yaak.app/docs/collaboration/local-directory-git-sync), YAML |
| **GraphQL, gRPC, WebSocket** | Planned | [Yes](https://learning.postman.com/docs/use/send-requests/protocols/protocols) | [Yes](https://docs.usebruno.com/send-requests/overview) | [Yes](https://github.com/Kong/insomnia) | [Yes](https://github.com/mountain-loop/yaak) |
| **Command line** | [Runs collections](https://omniboxcreator.github.io/iamapi-desktop/docs/help/command-line.html) | [Runs collections](https://learning.postman.com/docs/postman-cli/postman-cli-run-collection) | [Runs collections](https://github.com/usebruno/bruno) | [Runs collections](https://developer.konghq.com/inso-cli/) | [Sends requests and folders](https://yaak.app/docs/getting-started/cli-usage) |

<sub>Read on each publisher’s own pages on December 31, 2026. Prices are for annual billing where the page offers it. Product names belong to their owners, who have no link with IamApi. Something changed? [Open an issue](https://github.com/OmniboxCreator/iamapi-desktop/issues).</sub>

### What comes next

Everything below will be free, like the rest. The order may change and there are no promised dates.

1. **Identity and certificates** — OAuth 2.0 tokens bound to a key (DPoP), a signed key instead of a client secret (`private_key_jwt`), settings read from the server, and the likely reason when a token is refused.
2. **History, proof and documentation** — Keep past sends, compare two of them, export one as a file to attach to a ticket. OpenAPI and Insomnia imports, code snippets, generated documentation.
3. **More protocols** — Protobuf over HTTP and GraphQL first, then SSE, WebSocket, SOAP and gRPC.
4. **Teamwork** — Git inside the app, several workspaces, OpenAPI updates that keep your edits, company vaults such as HashiCorp Vault and 1Password.

[Tell us what you need first](https://github.com/OmniboxCreator/iamapi-desktop/discussions). If your network uses NTLM, Kerberos or client certificates, your report helps.

### Try it in two minutes

1. On the empty home screen, choose **Explore IamApi**. It imports three example requests, offline. Only **Send** contacts the public JSONPlaceholder service.
2. Open the first request and press **Ctrl + Enter**.
3. In **Tests**, choose **Add assertion** and keep `res.status`, `eq` and `200`.
4. Select **Run the scripts and tests of “…” until the application closes**, send again and open **Results**.

[Replace Postman: what changes](https://omniboxcreator.github.io/iamapi-desktop/postman-alternative.html) · [Move from Postman, Bruno or Insomnia](https://omniboxcreator.github.io/iamapi-desktop/migration-en.html) · [Try it with your team](https://omniboxcreator.github.io/iamapi-desktop/enterprise-en.html) · [One-minute video](https://omniboxcreator.github.io/iamapi-desktop/en.html#demo)

### [Support IamApi](SUPPORT.md)

A clear bug report, a patch or a donation helps. [Ko-fi](https://ko-fi.com/iamapi) · [GitHub Sponsors](https://github.com/sponsors/OmniboxCreator). Remove private data from your examples first.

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

The workspace also builds the command line: `cargo run -p iamapi-cli -- --help`.

## Français

**Le client API qui demande avant d’envoyer un secret ailleurs.**

Envoyez des requêtes HTTP, ajoutez des scripts, exécutez des collections entières avec leurs tests et gardez tout en fichiers YAML lisibles, à côté de votre code. Libre et gratuit, pour Windows et Linux. Sans compte, sans télémétrie, sans version payante.

**[Télécharger pour Windows x64 · v0.5.0 (.exe)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.5.0/IamApi-0.5.0-windows-x64.exe)** · [Ubuntu 24.04 x64 (.deb)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.5.0/IamApi-0.5.0-linux-x64.deb) · [Linux x64 (.tar.gz)](https://github.com/OmniboxCreator/iamapi-desktop/releases/download/v0.5.0/IamApi-0.5.0-linux-x64.tar.gz)

[Site](https://omniboxcreator.github.io/iamapi-desktop/) · [Documentation](https://omniboxcreator.github.io/iamapi-desktop/docs/fr/) · [Notes de version et SHA-256](https://github.com/OmniboxCreator/iamapi-desktop/releases/tag/v0.5.0) · [Installation · Scoop · WinGet](docs/install.md#français)

> Préversion non signée · WebView2 sous Windows · Utilisez des données de test.

![Une requête POST avec son corps JSON à gauche et la réponse 201 Created à droite · données de démonstration](site/images/request-fr.webp)

### Pourquoi IamApi

- **Vos secrets ne vont qu’aux serveurs que vous connaissez.** Ils restent dans un coffre chiffré sur votre poste, et la collection n’en garde que le nom. Si une adresse change, après un `git pull` par exemple, IamApi s’arrête et demande. Les scripts suivent la même règle, serveur par serveur. Trois cas passent sans question : le premier serveur d’une collection, un nouveau secret qui va à un serveur qu’elle emploie déjà, et votre propre poste.
- **Un diff Git que vos collègues savent lire.** Une requête, c’est un fichier YAML. IamApi ne réécrit que ce que vous avez changé et garde vos commentaires. Le format est OpenCollection YAML, comme dans Bruno : le même dossier s’ouvre dans les deux.
- **Votre travail Postman suit, scripts compris.** Les appels `pm.*` pris en charge sont traduits et les valeurs secrètes vont au coffre. Un rapport liste ce qui est repris en entier, en partie ou laissé de côté, et vous pouvez annuler le dernier import tant que l’application reste ouverte.
- **La production se voit.** Dans un environnement protégé, la fenêtre change de couleur, et chaque requête qui écrit montre son adresse réelle et attend votre réponse.

<details>
<summary>Captures : un script et ses tests, la chronologie, une écriture en production</summary>

![Un script qui demande un jeton, trois vérifications réussies et le journal du script](site/images/scripts-fr.webp)

![Chronologie d’une requête, du DNS au téléchargement, avec les en-têtes envoyés](site/images/timeline-fr.webp)

![La question posée avant une écriture en production](site/images/production-fr.webp)

</details>

### Ce que contient le téléchargement

| | |
|---|---|
| **Requêtes** | HTTP/1.1 et HTTP/2, les sept méthodes usuelles. JSON, XML, texte, formulaire, multipart, fichiers. Collage de cURL. |
| **Authentification** | Bearer, Basic, clé d’API, Digest, OAuth 2.0 avec PKCE, OAuth 1.0, AWS v4, WSSE, Akamai EdgeGrid, NTLM, Kerberos. |
| **Réseaux d’entreprise** | Proxy du système, script PAC et, sous Windows, détection automatique. Certificats clients, autorités ajoutées, session Windows ouverte. Essayés sur un domaine Windows de test, pas encore sur un vrai réseau d’entreprise. |
| **Secrets** | Coffre chiffré, dont la clé est dans le trousseau du système ou derrière une phrase de passe. Clés d’un fichier `.env` avec votre accord. |
| **Scripts et tests** | API `bru.*`, 28 opérateurs sans code, requêtes envoyées par les scripts, journal, pages `bru.visualize`. Coupés tant que vous ne les autorisez pas pour une collection. |
| **Collections entières** | Exécuter un dossier ou une collection dans l’ordre, avec étiquettes, délais, données CSV ou JSON et itérations de front. Rapports HTML, JUnit et JSON. |
| **Ligne de commande** | `iamapi-cli`, à télécharger à part, pour le terminal et [l’intégration continue](https://omniboxcreator.github.io/iamapi-desktop/docs/fr/help/continuous-integration.html). |
| **Réponses** | Mises en forme ou brutes, recherche, aperçu HTML isolé, chronologie étape par étape, enregistrement à l’octet près. |
| **Au quotidien** | Environnements, cookies, raccourcis clavier, recherche générale, thèmes sombre et clair, français et anglais. |

### Face aux autres outils

Prenez un autre outil aujourd’hui s’il vous faut GraphQL, gRPC ou WebSocket. Prenez IamApi si vos requêtes portent de vrais identifiants, traversent un réseau d’entreprise ou se relisent dans Git.

| | IamApi | Postman | Bruno | Insomnia | Yaak |
|---|---|---|---|---|---|
| **Prix au travail** | Gratuit, toutes les fonctions | Offre gratuite pour 1 personne. [Solo à 9 $, Team à 19 $](https://www.postman.com/pricing/) par personne et par mois | Édition gratuite. [Pro dès 6 $](https://www.usebruno.com/pricing) par personne et par mois | Offre gratuite. [Pro à 12 $](https://insomnia.rest/pricing) par personne et par mois | Licence exigée, [dès 79 $ par an](https://yaak.app/pricing) |
| **Compte** | Aucun | [Exigé pour les espaces de travail](https://learning.postman.com/docs/getting-started/basics/using-api-client/), pas pour une requête seule | [Aucun](https://docs.usebruno.com/introduction/getting-started) | [Exigé pour la plupart des fonctions](https://github.com/Kong/insomnia), pas pour le Scratch Pad | [Aucun](https://yaak.app/docs/getting-started/security-and-privacy) pour utiliser l’application |
| **Statistiques d’usage** | Aucune | Voir sa [politique de confidentialité](https://privacy.postman.com/policies/) | [Actives au départ](https://docs.usebruno.com/get-started/configure/settings), désactivables | [Désactivables](https://developer.konghq.com/insomnia/collected-data/) | [Aucune](https://yaak.app/docs/getting-started/security-and-privacy) |
| **Fichiers dans votre dépôt Git** | Oui, YAML | [Oui](https://learning.postman.com/docs/use/native-git/overview) | [Oui](https://docs.usebruno.com/opencollection-yaml/overview), même format YAML | [Oui](https://insomnia.rest/pricing), gratuit jusqu’à 3 personnes | [Oui](https://yaak.app/docs/collaboration/local-directory-git-sync), YAML |
| **GraphQL, gRPC, WebSocket** | Prévu | [Oui](https://learning.postman.com/docs/use/send-requests/protocols/protocols) | [Oui](https://docs.usebruno.com/send-requests/overview) | [Oui](https://github.com/Kong/insomnia) | [Oui](https://github.com/mountain-loop/yaak) |
| **Ligne de commande** | [Joue les collections](https://omniboxcreator.github.io/iamapi-desktop/docs/fr/help/command-line.html) | [Joue les collections](https://learning.postman.com/docs/postman-cli/postman-cli-run-collection) | [Joue les collections](https://github.com/usebruno/bruno) | [Joue les collections](https://developer.konghq.com/inso-cli/) | [Envoie requêtes et dossiers](https://yaak.app/docs/getting-started/cli-usage) |

<sub>Relevé sur les pages de chaque éditeur le 31 décembre 2026. Prix en facturation annuelle quand la page la propose. Les noms de produits appartiennent à leurs propriétaires, sans lien avec IamApi. Quelque chose a changé ? [Ouvrez un ticket](https://github.com/OmniboxCreator/iamapi-desktop/issues).</sub>

### Ce qui arrive ensuite

Tout ce qui suit sera gratuit, comme le reste. L’ordre peut changer et aucune date n’est promise.

1. **Identité et certificats** — Jetons OAuth 2.0 liés à une clé (DPoP), clé qui signe à la place du secret client (`private_key_jwt`), réglages lus sur le serveur, et la raison probable quand un jeton est refusé.
2. **Historique, preuves et documentation** — Garder les envois passés, en comparer deux, en exporter un dans un fichier à joindre à un ticket. Imports OpenAPI et Insomnia, extraits de code, documentation générée.
3. **D’autres protocoles** — Protobuf sur HTTP et GraphQL d’abord, puis SSE, WebSocket, SOAP et gRPC.
4. **Travail en équipe** — Git dans l’application, plusieurs espaces de travail, mises à jour OpenAPI qui gardent vos retouches, coffres d’entreprise comme HashiCorp Vault et 1Password.

[Dites-nous ce qu’il vous faut en premier](https://github.com/OmniboxCreator/iamapi-desktop/discussions). Si votre réseau emploie NTLM, Kerberos ou des certificats clients, votre retour nous aide.

### Essayer en deux minutes

1. Sur l’accueil vide, choisissez **Découvrir IamApi**. Trois requêtes d’exemple s’importent, hors ligne. Seul **Envoyer** contacte le service public JSONPlaceholder.
2. Ouvrez la première requête et faites **Ctrl + Entrée**.
3. Dans **Tests**, choisissez **Ajouter une assertion** et gardez `res.status`, `eq` et `200`.
4. Cochez **Exécuter les scripts et tests de « … » jusqu’à la fermeture de l’application**, renvoyez et ouvrez **Résultats**.

[Remplacer Postman : ce qui change](https://omniboxcreator.github.io/iamapi-desktop/alternative-postman.html) · [Venir de Postman, Bruno ou Insomnia](https://omniboxcreator.github.io/iamapi-desktop/migration.html) · [Essayer en équipe](https://omniboxcreator.github.io/iamapi-desktop/enterprise.html) · [Vidéo d’une minute](https://omniboxcreator.github.io/iamapi-desktop/index.html#demo)

### [Soutenir IamApi](SUPPORT.md)

Un rapport de bug clair, une correction ou un don fait avancer le projet. [Ko-fi](https://ko-fi.com/iamapi) · [GitHub Sponsors](https://github.com/sponsors/OmniboxCreator). Retirez d’abord les données privées de vos exemples.

### Compiler

Installez Rust 1.99 ou plus récent, Node.js 24 et les [prérequis Tauri 2](https://v2.tauri.app/start/prerequisites/). Suivez les [commandes de compilation](#build-from-source). La démo navigateur simule les réponses.

L’espace de travail construit aussi la ligne de commande : `cargo run -p iamapi-cli -- --help`.

## License / Licence

[MIT](LICENSE). Third-party components retain their own licenses. Voir aussi les licences dans `vendor/`.

<!-- sponsors -->
<!-- /sponsors -->
