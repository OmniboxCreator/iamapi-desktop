# Installation · IamApi Desktop

[Releases](https://github.com/OmniboxCreator/iamapi-desktop/releases) · [Français](#français) · [English](#english)

## Français

**Préversion x64 non signée.** Utilisez des données de test. Téléchargez le fichier de votre plateforme et `SHA256SUMS.txt` depuis la même version. Comparez les empreintes avant de lancer le programme. Une empreinte détecte une différence de fichier. Elle ne prouve pas l’identité de l’éditeur.

- **Windows** — WebView2 requis. Placez le fichier EXE dans un dossier personnel. Fermez l’ancienne version avant de la remplacer. Respectez les règles de sécurité du poste.
- **Ubuntu 24.04** — Le paquet Debian installe la commande `iamapi` et un raccourci. APT résout les dépendances.
- **Linux x64** — L’archive contient le même exécutable et la licence. Elle utilise les bibliothèques du système, dont glibc 2.39 ou plus récent, GTK 3 et WebKitGTK 4.1. La compatibilité avec les autres distributions reste à vérifier. En cas d’écran vide, essayez `./iamapi --rendu 2` dans le dossier extrait.
- **Ligne de commande** — `iamapi-cli` a ses propres archives dans la même version. Voyez la [documentation](https://omniboxcreator.github.io/iamapi-desktop/docs/fr/help/command-line.html).

Les commandes ci-dessous visent la version 0.5.0. Pour les versions suivantes, adaptez les noms de fichiers.

## English

**Unsigned x64 preview.** Use test data. Download the asset for your platform and SHA256SUMS.txt from the same release. Compare hashes before launching. A checksum detects file changes and does not authenticate the publisher.

- **Windows** — Requires WebView2. Keep the executable in a personal folder. Quit before replacing it. Follow your organization’s security policies.
- **Ubuntu 24.04** — APT installs dependencies, the `iamapi` command and a desktop entry.
- **Linux x64** — The archive ships the same binary and license. Requires compatible system libraries including glibc 2.39 or newer, GTK 3 and WebKitGTK 4.1. Other distributions are unverified. For a blank window, try `./iamapi --rendu 2` in the extracted folder.
- **Command line** — `iamapi-cli` has its own archives in the same release. See the [documentation](https://omniboxcreator.github.io/iamapi-desktop/docs/help/command-line.html).

The commands below use 0.5.0. Adjust filenames for later versions.

### Windows · PowerShell

```powershell
Get-FileHash .\IamApi-0.5.0-windows-x64.exe -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

### Ubuntu 24.04 · APT

```sh
grep '  IamApi-0.5.0-linux-x64.deb$' SHA256SUMS.txt | sha256sum --check - &&
sudo apt install ./IamApi-0.5.0-linux-x64.deb
```

### Linux · tar

```sh
grep '  IamApi-0.5.0-linux-x64.tar.gz$' SHA256SUMS.txt | sha256sum --check - &&
mkdir iamapi-0.5.0 &&
tar -xzf IamApi-0.5.0-linux-x64.tar.gz -C iamapi-0.5.0 &&
./iamapi-0.5.0/iamapi
```

### Windows · Scoop

Le dépôt du projet sert de bucket Scoop. / Use the project's own Scoop bucket.

```powershell
scoop bucket add iamapi https://github.com/OmniboxCreator/iamapi-desktop
scoop install iamapi/iamapi
```

### Windows · WinGet

[Manifeste local du projet](../winget/OmniboxCreator.IamApi.yaml). Depuis une copie de la branche main, si votre politique autorise les manifestes locaux. Aucune inscription au catalogue communautaire annoncée.

Use the local manifest from a checkout of main where local manifests are allowed. This is separate from the community catalog.

```powershell
winget validate --manifest .\winget\OmniboxCreator.IamApi.yaml
winget install --manifest .\winget\OmniboxCreator.IamApi.yaml
```

### Données · Data

Sauvegardez vos collections et le dossier indiqué dans **Réglages → À propos**. Pour le mode portable, gardez le dossier existant `iamapi-data` à côté du nouvel exécutable, dans un répertoire personnel accessible en écriture. Évitez les répertoires gérés par un gestionnaire de paquets pour les données portables.

Back up collections and the data folder in **Settings → About**. In portable mode keep the existing `iamapi-data` folder next to the new executable in a writable, private directory. Keep portable data out of package-managed folders.
