# Changelog

## 0.5.0 · Windows & Linux preview

- Run a folder or a whole collection: right-click it in the tree and choose **Run…**. Pick the requests, their order, tags, iterations and delay, or give a CSV or JSON file to play one iteration per row. Results come in as they arrive, and each response stays readable.
- Save the results as an HTML page, JUnit or JSON. Known secrets are masked. Headers and bodies are left out unless you ask for them.
- A run starts afresh, without the cookies and variables of your other requests. Each agreement is asked once. In a protected environment, one question lists the requests that write, and a write it did not list asks again.
- The `iamapi-cli` command is now a download of its own, for Windows x64 and Linux x64 with glibc 2.28 or later. It sends one request or plays a folder or a collection, writes the same reports, and its exit code says why a run failed.
- A GitHub action, a `Dockerfile` and ready-made examples for GitHub, GitLab, Jenkins and Azure DevOps run your collections in continuous integration.
- NTLM, Kerberos, Windows proxies and client certificates are now checked on a Windows test domain: Samba domain controller, Squid proxies, Apache and IIS sites, a joined Windows 10 computer and a Linux computer with `kinit`. They are not tested on a real company network yet.
- When a server refuses a Kerberos ticket, the error says why: clock too far off, expired ticket, or service name registered on another account. A large body sent through a proxy that asks for authentication no longer stalls now and then.
- An OAuth 2.0 token now asks before it goes to a server for the first time, and never follows a redirect to one you have not accepted. Expect one question per server after the upgrade. An agreement given for a secret does not cover the token: on the command line, add `--allow-host`.
- When IamApi asks before a secret or a token goes to a server, it now masks only the part of the address that comes from your own secrets. What the collection or a script chose can always be read.
- What a script reads on your computer or your network leaves only for servers you accepted. A proxy chosen by a PAC script you typed in the settings asks before it receives your Windows session.
- Imports move more secrets to the vault: names such as `token_prod`, `API_KEY_DEV` or `password_admin` were left in clear text. If you imported a collection with an earlier version, look for such variables and make them secret before you share it. These names are also masked in script logs and reports.
- `bru.runner` works in scripts: `setNextRequest`, `skipRequest`, `stopExecution`, and `iterationData` for the current row. A failing script shows every call that led to the error, and whether it belongs to the collection, a folder or the request.
- More is set on screen instead of in the file: the proxy and client certificates of a collection, the parents of an environment, the type of a variable, token renewal and added parameters in OAuth 2.0, the order of scripts, and a value of the response kept without writing a script.
- Create a collection while saving a request, from the search or from the home screen. New collections, and those that get their first secret, keep `.env` out of Git with a line in `.gitignore`.
- Withdraw an agreement given to a proxy, an open session, an AWS profile, an OAuth 2.0 token or an unchecked certificate, in the same place as accepted servers.
- On Windows, moving a folder or a request to the Recycle Bin no longer fails because another program is reading one of its files at that moment.
- The proxy password is forgotten when the address of the proxy changes, and a file named in the settings without the system dialog asks first.
- Before upgrading, close 0.4.0 and back up your collections and local data folder. If you built the command yourself, note that its exit codes are now more precise: a missing secret or agreement gives 6 instead of 1 or 2.
- Windows x64 requires WebView2. Linux x64 packages target Ubuntu 24.04. This preview is unsigned. Use test data.

- Exécutez un dossier ou une collection entière : clic droit dans l’arbre, puis **Exécuter…**. Choisissez les requêtes, leur ordre, les étiquettes, les itérations et le délai, ou donnez un fichier CSV ou JSON pour jouer une itération par ligne. Le bilan se remplit au fur et à mesure, et chaque réponse reste lisible.
- Enregistrez le bilan en page HTML, en JUnit ou en JSON. Les secrets connus y sont masqués. Les en-têtes et les corps n’y sont que si vous les demandez.
- Une série part à neuf, sans les cookies ni les variables de vos autres requêtes. Chaque accord se demande une fois. Dans un environnement protégé, une seule question cite les requêtes qui écrivent, et une écriture qu’elle ne citait pas redemande.
- La commande `iamapi-cli` se télécharge maintenant à part, pour Windows x64 et pour Linux x64 avec glibc 2.28 ou plus récent. Elle envoie une requête ou joue un dossier ou une collection, écrit les mêmes rapports, et son code de sortie dit pourquoi une série a échoué.
- Une action GitHub, un `Dockerfile` et des exemples prêts pour GitHub, GitLab, Jenkins et Azure DevOps jouent vos collections en intégration continue.
- NTLM, Kerberos, les proxys Windows et les certificats client sont maintenant essayés sur un domaine Windows de test : contrôleur de domaine Samba, proxys Squid, sites Apache et IIS, poste Windows 10 rattaché et poste Linux avec `kinit`. Ils ne le sont pas encore sur un vrai réseau d’entreprise.
- Quand un serveur refuse un ticket Kerberos, l’erreur dit pourquoi : horloge trop décalée, ticket expiré, ou nom de service déclaré sur un autre compte. Un gros corps envoyé à travers un proxy qui demande une authentification ne se bloque plus de temps en temps.
- Un jeton OAuth 2.0 demande votre accord avant de partir pour la première fois vers un serveur, et ne suit jamais une redirection vers un serveur que vous n’avez pas accepté. Attendez-vous à une question par serveur après la mise à jour. L’accord donné pour un secret ne vaut pas pour le jeton : en ligne de commande, ajoutez `--allow-host`.
- Quand IamApi demande votre accord avant d’envoyer un secret ou un jeton à un serveur, il ne masque plus que la partie de l’adresse qui vient de vos propres secrets. Ce que la collection ou un script a choisi se lit toujours.
- Ce qu’un script lit sur votre poste ou votre réseau ne part que vers des serveurs que vous avez acceptés. Un proxy choisi par un script PAC saisi dans les réglages demande votre accord avant de recevoir votre session Windows.
- Les imports rangent plus de secrets au coffre : des noms comme `token_prod`, `API_KEY_DEV` ou `password_admin` restaient en clair. Si vous avez importé une collection avec une version précédente, cherchez ces variables et rendez-les secrètes avant de la partager. Ces noms sont aussi masqués dans les journaux des scripts et les rapports.
- `bru.runner` fonctionne dans les scripts : `setNextRequest`, `skipRequest`, `stopExecution`, et `iterationData` pour la ligne en cours. Un script en échec montre chaque appel qui a mené à l’erreur, et s’il est celui de la collection, d’un dossier ou de la requête.
- Plus de choses se règlent à l’écran au lieu du fichier : proxy et certificats client d’une collection, parents d’un environnement, type d’une variable, renouvellement du jeton et paramètres ajoutés en OAuth 2.0, ordre des scripts, et une valeur de la réponse gardée sans écrire de script.
- Créez une collection en enregistrant une requête, depuis la recherche ou depuis l’accueil. Une collection nouvelle, ou qui reçoit son premier secret, garde `.env` hors de Git par une ligne dans `.gitignore`.
- Retirez l’accord donné à un proxy, à une session ouverte, à un profil AWS, à un jeton OAuth 2.0 ou à un certificat non contrôlé, au même endroit que les serveurs acceptés.
- Sous Windows, mettre un dossier ou une requête à la corbeille n’échoue plus parce qu’un autre programme lit un de ses fichiers à cet instant.
- Le mot de passe du proxy est oublié quand l’adresse du proxy change, et un fichier nommé dans les réglages sans passer par le dialogue du système demande d’abord votre accord.
- Avant la mise à jour, fermez la version 0.4.0 et sauvegardez vos collections et votre dossier de données. Si vous compiliez la commande vous-même, ses codes de sortie sont plus précis : un secret ou un accord manquant donne 6 au lieu de 1 ou 2.
- Sous Windows x64, installez WebView2. Les paquets Linux x64 ciblent Ubuntu 24.04. Cette préversion est non signée. Utilisez des données de test.

## 0.4.0 · Windows & Linux preview

- A script can request a token, keep it in memory until the app closes and add it to your request. With `bru.runRequest` it can also run another request from the same collection.
- Scripts can read the secrets of their collection but only contact servers you have accepted. One refusal stops the whole send. Review or revoke accepted servers at any time.
- If a script changed outside the app, after a `git pull` for example, IamApi asks before running it again. In a protected environment you also confirm each write a script sends.
- Scripts read and write the cookies of their collection with `bru.cookies` and `bru.cookies.jar()`. A cookie they read counts as a secret: storing one for a server you have not accepted asks first.
- Import translates the supported `pm.*` calls, cookies, `pm.vault` and `pm.visualizer` included. A call without an equivalent keeps the script as a comment, and the report names what to adapt. Secret values found in scripts move to the vault.
- Read `console.log` output and tables from scripts under **Results**. When a script stops a send, the end of its log follows the error.
- Approvals to read or send a `.env` key now last until the app closes instead of one send. Server approvals for scripts appear next to those for secrets.
- Secrets become readable again when the system keyring recovers after a failure.
- On first launch, the window now fits your screen instead of extending below the taskbar. So do HTML previews and pages made by scripts.
- With your approval, a script can store a secret such as a renewed token in the vault with `bru.setSecretVar`. Pages made with `bru.visualize` or `pm.visualizer` open in their own isolated window, and each server they load files from needs your approval.
- Before upgrading, close 0.3.0 and back up your collections and local data folder. The first send from a script to each server now asks for your approval.
- After importing a Postman collection that uses its vault, fill in the `vault_…` secret variables. The exported collection does not contain their values.
- Windows x64 requires WebView2. Linux x64 packages target Ubuntu 24.04. This preview is unsigned. Use test data.

- Un script peut demander un jeton, le garder en mémoire jusqu’à la fermeture de l’application et l’ajouter à votre requête. Avec `bru.runRequest`, il peut aussi jouer une autre requête de la collection.
- Les scripts peuvent lire les secrets de leur collection, mais ne contactent que les serveurs que vous avez acceptés. Un seul refus arrête tout l’envoi. Consultez ou retirez ces accords à tout moment.
- Si un script a changé hors de l’application, après un `git pull` par exemple, IamApi vous demande avant de le rejouer. Dans un environnement protégé, vous confirmez aussi chaque écriture envoyée par un script.
- Les scripts lisent et écrivent les cookies de leur collection avec `bru.cookies` et `bru.cookies.jar()`. Un cookie lu compte comme un secret : en poser un pour un serveur que vous n’avez pas accepté demande votre accord.
- L’import traduit les appels `pm.*` pris en charge, cookies, `pm.vault` et `pm.visualizer` compris. Un appel sans équivalent laisse le script en commentaire, et le rapport nomme ce qu’il faut adapter. Les valeurs secrètes trouvées dans les scripts vont au coffre.
- Lisez les messages `console.log` et les tableaux des scripts dans **Résultats**. Quand un script arrête un envoi, la fin de son journal suit l’erreur.
- L’accord pour lire ou envoyer une clé du fichier `.env` vaut maintenant jusqu’à la fermeture de l’application, et non pour un seul envoi. Les serveurs acceptés pour les scripts s’affichent avec ceux des secrets.
- Les secrets redeviennent lisibles quand le trousseau du système répond de nouveau après une panne.
- Au premier lancement, la fenêtre tient maintenant dans l’écran au lieu de passer sous la barre des tâches. Les aperçus HTML et les pages des scripts aussi.
- Avec votre accord, un script peut ranger un secret au coffre, un jeton renouvelé par exemple, avec `bru.setSecretVar`. Les pages faites avec `bru.visualize` ou `pm.visualizer` s’ouvrent dans leur propre fenêtre isolée, et chaque serveur dont elles chargent un fichier demande votre accord.
- Avant la mise à jour, fermez la version 0.3.0 et sauvegardez vos collections et votre dossier de données. Le premier envoi d’un script vers chaque serveur demande maintenant votre accord.
- Après l’import d’une collection Postman qui utilise son coffre, saisissez les variables secrètes `vault_…`. La collection exportée ne contient pas leurs valeurs.
- Sous Windows x64, installez WebView2. Les paquets Linux x64 ciblent Ubuntu 24.04. Cette préversion est non signée. Utilisez des données de test.

## 0.3.0 · Windows & Linux preview

- Add a response check in **Tests** with one of 28 operators. For example, compare `res.status` with `200` using `eq`.
- Run scripts before a request or after a response. Inspect test results and tables alongside the response. Enable JavaScript only for collections you trust. Local modules require separate permission.
- Use global variables, generated values and prompts. Global settings store values in plain text. Keep credentials in the vault and review or revoke approved servers per secret.
- Import supported Postman response checks and variable operations. Review skipped scripts and check the destination before sending.
- Windows x64 requires WebView2. Linux x64 packages target Ubuntu 24.04. This preview is unsigned. Use test data.
- Close 0.2.0 before replacing the application. Back up your collections and local data folder first. Existing collections may contain scripts. Execution is opt-in.

- Enregistrez une requête dans une collection. Dans **Tests**, ajoutez une vérification avec l’un des 28 opérateurs. Par exemple, comparez `res.status` à `200` avec `eq`.
- Exécutez des scripts avant la requête ou après la réponse. Consultez les résultats et les tableaux à côté de la réponse. Activez JavaScript uniquement pour les collections de confiance. Les modules locaux exigent une autorisation distincte.
- Utilisez des variables globales, générées ou saisies à chaque envoi. Les réglages globaux sont enregistrés en clair. Gardez les secrets dans le coffre et consultez ou révoquez les serveurs autorisés pour chaque secret.
- Importez les vérifications de réponse et opérations sur les variables Postman prises en charge. Relisez les scripts ignorés et vérifiez la destination avant l’envoi.
- Sous Windows x64, installez WebView2. Les paquets Linux x64 ciblent Ubuntu 24.04. Cette préversion est non signée. Utilisez des données de test.
- Sauvegardez vos collections et vos données locales, puis fermez la version 0.2.0 avant de remplacer l’application. Les collections existantes peuvent contenir des scripts. Leur exécution nécessite votre accord.

## 0.2.0 · Windows & Linux preview

- First Linux x64 packages for Ubuntu 24.04, alongside the portable Windows executable.
- Select **Explore IamApi** from the empty home screen to preview and import three sample requests offline. Only Send contacts JSONPlaceholder.
- **Settings → About → Check now** reads the latest published number from GitHub Pages over a direct connection. No background checks or automatic installs.
- Optional donation suggestions and opt-in recognition for company sponsors. All features remain free.
- Close 0.1.0 before replacing its executable. Keep your collections and local data folder, including any adjacent `iamapi-data` directory. Back up test data first.

## 0.1.0 · Windows preview

First public Windows x64 build. Send HTTP requests, import cURL, inspect responses and keep YAML collections alongside your code. Credentials stay in the local vault. Includes French and English interfaces and optional sponsorship links.

This preview is unsigned. Use test data. Windows proxy, NTLM and Kerberos support still need validation on enterprise networks.
