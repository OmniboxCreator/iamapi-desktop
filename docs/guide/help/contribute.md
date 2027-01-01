---
description: Report a problem, correct this documentation, translate or change the code of IamApi, and what the license allows.
---
# Contribute and license

IamApi is open source. A clear bug report is already a real help. English and French are welcome.

## Report or suggest

- [Report a bug or suggest a feature](https://github.com/OmniboxCreator/iamapi-desktop/issues/new/choose). Give the steps, the version shown in **Settings → About** and your system.
- [Ask a question](https://github.com/OmniboxCreator/iamapi-desktop/discussions).
- [Report a security problem privately](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/SECURITY.md), never in a public issue.

Use fictional data. Never publish a token, a cookie, an internal address or a real collection.

## Correct this documentation

Each page has a link to its file on GitHub. The pages are in `docs/guide`, in English at the root and in French under `fr`. Change both languages.

```sh
cd docs/guide
npm ci
npm run dev
```

The examples are in `docs/guide/examples` and are run by the tests of the project. Before you propose a change, check from the root of the repository that the pages still match the code:

```sh
python3 scripts/docs.py
```

## Change the code

The [contribution guide](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/CONTRIBUTING.md) lists the steps and the checks, and the [README](https://github.com/OmniboxCreator/iamapi-desktop#build-from-source) explains how to build. Discuss a large change in an issue first.

## Support the project

Donations through [Ko-fi](https://ko-fi.com/iamapi) or [GitHub Sponsors](https://github.com/sponsors/OmniboxCreator) are optional. They unlock nothing: every feature stays free.

## License

IamApi is under the [MIT License](https://github.com/OmniboxCreator/iamapi-desktop/blob/main/LICENSE). You may use it, change it and share it, at work too, as long as you keep the license text. It comes without warranty. The libraries it includes keep their own licenses.
