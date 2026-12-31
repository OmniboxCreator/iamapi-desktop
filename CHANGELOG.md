# Changelog

## Unreleased · 0.4.0

- A script can request a token, keep it in memory until the app closes and add it to your request. With `bru.runRequest` it can also run another request from the same collection.
- Scripts can read the secrets of their collection but only contact servers you have accepted. One refusal stops the whole send. Review or revoke accepted servers at any time.
- If a script changed outside the app, after a `git pull` for example, IamApi asks before running it again. In a protected environment you also confirm each write a script sends.
- Import translates the supported `pm.*` calls. A script using `pm.vault`, `pm.cookies` or `pm.visualizer` is kept as a comment and the report names what to adapt. Secret values found in scripts move to the vault.
- Read `console.log` output and tables from scripts under **Results**. When a script stops a send, the end of its log follows the error.
- Approvals to read or send a `.env` key now last until the app closes instead of one send. Server approvals for scripts appear next to those for secrets.
- Secrets become readable again when the system keyring recovers after a failure.

- Un script peut demander un jeton, le garder en mémoire jusqu’à la fermeture de l’application et l’ajouter à votre requête. Avec `bru.runRequest`, il peut aussi jouer une autre requête de la collection.
- Les scripts peuvent lire les secrets de leur collection, mais ne contactent que les serveurs que vous avez acceptés. Un seul refus arrête tout l’envoi. Consultez ou retirez ces accords à tout moment.
- Si un script a changé hors de l’application, après un `git pull` par exemple, IamApi vous demande avant de le rejouer. Dans un environnement protégé, vous confirmez aussi chaque écriture envoyée par un script.
- L’import traduit les appels `pm.*` pris en charge. Un script qui emploie `pm.vault`, `pm.cookies` ou `pm.visualizer` est gardé en commentaire et le rapport nomme ce qu’il faut adapter. Les valeurs secrètes trouvées dans les scripts vont au coffre.
- Lisez les messages `console.log` et les tableaux des scripts dans **Résultats**. Quand un script arrête un envoi, la fin de son journal suit l’erreur.
- L’accord pour lire ou envoyer une clé du fichier `.env` vaut maintenant jusqu’à la fermeture de l’application, et non pour un seul envoi. Les serveurs acceptés pour les scripts s’affichent avec ceux des secrets.
- Les secrets redeviennent lisibles quand le trousseau du système répond de nouveau après une panne.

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
