# IamApi

♡ [Ko-fi](https://ko-fi.com/iamapi) · [GitHub Sponsors](https://github.com/sponsors/OmniboxCreator)

**Your APIs. Your data. Your machine.** · [Français](#français) · [Support / Soutenir](SUPPORT.md)

A desktop API client built with Rust, Tauri and Svelte. Organize requests in local collections, switch environments and inspect responses. The interface is available in English and French.

**Development preview.** This repository contains source code. No official installer is available yet. Use test data while evaluating it.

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

IamApi est un client API de bureau en Rust, Tauri et Svelte. Organisez vos requêtes dans des collections locales, changez d’environnement et examinez les réponses en français ou en anglais.

**Version de développement.** Aucun installateur officiel pour le moment. Utilisez des données de test. Pour compiler, installez Rust 1.99 ou plus récent, Node.js 24 et les prérequis Tauri 2 de votre plateforme, puis suivez les commandes ci-dessus. La démo navigateur (`npm run dev`) simule le moteur de requêtes.

## License / Licence

[MIT](LICENSE). Third-party components retain their own licenses. Voir aussi les licences dans `vendor/`.
