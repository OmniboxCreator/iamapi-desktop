# Contributing · Contribuer

English and French are welcome. [Ask a question](https://github.com/OmniboxCreator/iamapi-desktop/discussions), [report a problem or suggest a feature](https://github.com/OmniboxCreator/iamapi-desktop/issues/new/choose) or [report a vulnerability privately](SECURITY.md).

## First patch

1. Check [the roadmap](ROADMAP.md) and existing issues. Discuss major changes before implementing them.
2. Fork the repo and create a branch from main. Follow the [build instructions](README.md#build-from-source).
3. Reproduce the problem with fictional data. Add a regression test. Update both locale files for text changes.
4. Run the relevant checks below. Open a focused pull request with the result, any skipped checks and sanitized screenshots for UI changes.

## Première contribution

1. Consultez la [feuille de route](ROADMAP.md) et les tickets existants. Discutez des changements importants avant de les développer.
2. Créez un fork et une branche depuis main. Suivez les [instructions de compilation](README.md#compiler).
3. Reproduisez le problème avec des données fictives. Ajoutez un test de régression. Modifiez les deux langues pour tout changement de texte.
4. Lancez les contrôles concernés. Décrivez le résultat et les tests omis dans la demande de fusion. Vérifiez les captures avant de les joindre.

## Checks · Vérifications

From the repository root / Depuis la racine du dépôt

```sh
python3 scripts/version.py
python3 scripts/docs.py
cd app
npm ci
npm run check
npm test
npm run build
cd src-tauri
cargo fmt --check
cargo test --locked --bin iamapi -- tests::agreement:: support_opens_only
```

[Release guide · Guide de publication](docs/releases.md)
