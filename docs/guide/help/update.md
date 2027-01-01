---
description: Check for a new version of IamApi, install it and keep your data.
---
# Update

Open **Settings → About** and choose **Check now**. IamApi tells you if a newer version exists. It never downloads or installs anything by itself. The check goes straight to GitHub Pages, without your proxy: where a proxy is mandatory it fails, so open the releases page instead.

1. Read [the notes of the version](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/CHANGELOG.md), above all what to do before upgrading.
2. Close IamApi, and [back up your collections and the data folder](/help/data#back-up).
3. Download the new file from [the releases page](https://github.com/OmniboxCreator/iamapi-desktop/releases) and check its SHA-256, as for [the first installation](/start/install).
4. Replace the old one:
   - on Windows, replace the `.exe`;
   - with Scoop, run `scoop update iamapi`;
   - on Ubuntu, install the new `.deb` over the old one;
   - with the archive, extract it again.

Your settings, drafts and secrets are kept. In portable mode, keep the `iamapi-data` folder next to the new program.

## Go back to an earlier version

If a newer version has already changed the format of the data, the older one refuses to open it and changes nothing. Put your backup back in place.

## This documentation

It describes the latest published version, whose number is at the top of the page. For what changed since yours, read the notes of the version.
