"""Portable Windows package definitions for the verified GitHub release."""
import json


def manifests(version, url, digest):
    homepage = "https://omniboxcreator.github.io/iamapi-desktop/"
    description = "Desktop HTTP client with local YAML collections and a credential vault"
    scoop = {
        "version": version,
        "homepage": homepage,
        "description": description,
        "license": "MIT",
        "architecture": {"64bit": {"url": url + "#/iamapi.exe", "hash": digest}},
        "bin": "iamapi.exe",
        "shortcuts": [["iamapi.exe", "IamApi"]],
        "notes": "Preview. Requires Microsoft Edge WebView2 Runtime.",
    }
    winget = f"""# yaml-language-server: $schema=https://aka.ms/winget-manifest.singleton.1.6.0.schema.json
PackageIdentifier: OmniboxCreator.IamApi
PackageVersion: {version}
PackageLocale: en-US
Publisher: OmniboxCreator
PackageName: IamApi
PackageUrl: {homepage}
License: MIT
LicenseUrl: https://github.com/OmniboxCreator/iamapi-desktop/blob/main/LICENSE
ShortDescription: {description}
InstallerType: portable
Commands:
  - iamapi
Installers:
  - Architecture: x64
    InstallerUrl: {url}
    InstallerSha256: {digest.upper()}
ManifestType: singleton
ManifestVersion: 1.6.0
"""
    return {
        "bucket/iamapi.json": json.dumps(scoop, indent=4) + "\n",
        "winget/OmniboxCreator.IamApi.yaml": winget,
    }
