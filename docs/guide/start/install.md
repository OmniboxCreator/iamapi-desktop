---
title: Install on Windows and Linux
description: Install IamApi on Windows or Linux, check the download, and choose where its data goes.
---
# Install

IamApi runs on Windows x64 and Linux x64. There is no version for macOS or for ARM processors.

This is an unsigned preview. Windows may warn you about an unknown publisher, and some companies block such programs. Follow the rules of your computer, and use test data.

Download the files from [the releases page](https://github.com/OmniboxCreator/iamapi-desktop/releases). Take `SHA256SUMS.txt` from the same version.

## Windows

The program is a single `.exe` file. Nothing to install, no administrator rights needed. It needs Microsoft Edge WebView2, which most Windows computers already have.

1. Put the file in a folder of your own.
2. Compare its SHA-256 with the one in `SHA256SUMS.txt`:

   ```powershell
   Get-FileHash .\IamApi-*-windows-x64.exe -Algorithm SHA256
   Get-Content .\SHA256SUMS.txt
   ```

3. Open it.

With [Scoop](https://scoop.sh), the project has its own bucket:

```powershell
scoop bucket add iamapi https://github.com/OmniboxCreator/iamapi-desktop
scoop install iamapi/iamapi
```

IamApi is not in the public WinGet catalog. The [installation notes](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/docs/install.md) explain how to use the local manifest of the project.

## Ubuntu 24.04

```sh
sha256sum --check --ignore-missing SHA256SUMS.txt
sudo apt install ./IamApi-*-linux-x64.deb
```

The package adds a menu entry and the `iamapi` command, which opens the application. It recommends `gnome-keyring`, where the key of [the vault](/vault/vault) is kept.

## Other Linux systems

The archive holds the same program. It uses the libraries of the system: glibc 2.39 or later, GTK 3 and WebKitGTK 4.1. Only Ubuntu 24.04 has been tested.

```sh
sha256sum --check --ignore-missing SHA256SUMS.txt
tar -xzf IamApi-*-linux-x64.tar.gz
./iamapi
```

If the window stays blank, see [Troubleshooting](/help/troubleshooting#the-window-stays-blank-on-linux).

## The command for a terminal

To send requests or run tests from a terminal or a continuous integration tool, there is a separate program, `iamapi-cli`, in the same releases. See [Command line](/help/command-line#install).

## Carry it with its data

By default, settings, drafts and secrets go to the data folder of your account. To keep them next to the program, on a separate disk for example, create a folder named `iamapi-data` beside it before the first start. IamApi then uses that folder only.

The key of the vault stays in the keyring of your system: on another computer, the secrets do not open and must be entered again, unless the vault has a passphrase.

Do not do this in a folder managed by a package manager: an update could remove it.

[Where each file is](/help/data) · [How to update](/help/update)
