# Changelog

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
