//! `.env` tenu hors de Git : Git lui-même dit si la règle écrite vaut, et rien d'autre ne change.

use super::*;
use std::process::Command;

const IGNORE: &str = ".gitignore";

/// Un dépôt, avec ces règles à sa racine et dans le dossier `api/boutique` de la collection. Vides : pas de fichier.
fn repository(project: &str, own: &str) -> (Bench, Collection) {
    let bench = Bench::with(&[("api/boutique/opencollection.yml", "info:\n  name: Essai\n")]);
    bench.write(".git/description", "");
    git(&bench, &["init", "-q"]);
    for (path, text) in [(IGNORE, project), ("api/boutique/.gitignore", own)] {
        if !text.is_empty() {
            bench.write(path, text);
        }
    }
    let collection = Collection::open(&bench.path("api/boutique")).unwrap();
    (bench, collection)
}

/// Ce que répond Git. `None` : ce Windows ne l'a pas.
fn git(bench: &Bench, args: &[&str]) -> Option<bool> {
    let mut git = Command::new("git");
    git.args(args).current_dir(bench.dir.path());
    // Ni les réglages ni les règles de la personne qui joue l'essai.
    git.env("GIT_CONFIG_GLOBAL", "/dev/null");
    git.env("GIT_CONFIG_NOSYSTEM", "1");
    let done = git.status();
    assert!(done.is_ok() || cfg!(windows), "{done:?}");
    done.ok().map(|done| done.success())
}

fn check(bench: &Bench, is_ignored: bool, rule: &str) {
    let found = git(bench, &["check-ignore", "-q", "api/boutique/.env"]);
    assert!(found.is_none_or(|found| found == is_ignored), "{rule:?}");
}

fn own(bench: &Bench) -> Option<String> {
    fs::read_to_string(bench.path("api/boutique/.gitignore")).ok()
}

#[test]
fn the_rule_is_added_at_the_end_and_git_follows_it() {
    for (before, after) in [
        ("", ".env\n"),
        ("node_modules\n", "node_modules\n.env\n"),
        ("node_modules", "node_modules\n.env\n"),
        ("# à nous\r\nbuild/\r\n", "# à nous\r\nbuild/\r\n.env\r\n"),
        // Aucune ne vise ce fichier.
        (".env.*\n", ".env.*\n.env\n"),
        (".env/\n", ".env/\n.env\n"),
        ("#.env\n", "#.env\n.env\n"),
        ("autre/.env\n", "autre/.env\n.env\n"),
        ("node_modules\n\ndist\n", "node_modules\n\ndist\n.env\n"),
        (".e\n", ".e\n.env\n"),
        // Garde tous les fichiers cachés, sans penser à celui-ci.
        ("*\n!.*\n", "*\n!.*\n.env\n"),
    ] {
        let (bench, collection) = repository("", before);
        check(&bench, false, before);
        collection.protect_dotenv().unwrap();
        assert_eq!(own(&bench).as_deref(), Some(after));
        check(&bench, true, before);
        // Une seule fois.
        collection.protect_dotenv().unwrap();
        assert_eq!(own(&bench).as_deref(), Some(after));
    }
}

#[test]
fn a_rule_already_there_is_enough() {
    for rule in [
        ".env\n",
        "/.env",
        "**/.env\n",
        ".env*\n",
        "*.env\n",
        ".*\n!.gitignore\n",
        "*\n!*.yml\n",
        "\u{feff}.env\n",
    ] {
        let (bench, collection) = repository("", rule);
        check(&bench, true, rule);
        collection.protect_dotenv().unwrap();
        assert_eq!(own(&bench).as_deref(), Some(rule));
    }
    // Celles du projet valent pour la collection qu'il contient.
    for rule in [".env\n", "api/boutique/.env\n", "/api/*/.env\n"] {
        let (bench, collection) = repository(rule, "");
        check(&bench, true, rule);
        collection.protect_dotenv().unwrap();
        assert_eq!(own(&bench), None, "{rule:?}");
    }
    let (bench, collection) = repository("/.env\n", "");
    collection.protect_dotenv().unwrap();
    assert_eq!(own(&bench).as_deref(), Some(".env\n"));
}

/// Validé exprès, `.env` n'est pas repris à l'équipe.
#[test]
fn a_dotenv_kept_on_purpose_stays_so() {
    for (project, rule) in [("", "!.env\n"), (".env\n", "!.env\n")] {
        let (bench, collection) = repository(project, rule);
        collection.protect_dotenv().unwrap();
        assert_eq!(own(&bench).as_deref(), Some(rule));
        check(&bench, false, project);
    }
}

/// Hors d'un dépôt, un `.gitignore` plus haut ne vaut pour rien : la collection en aura peut-être un à elle.
#[test]
fn outside_a_repository_only_its_own_rules_count() {
    let bench = Bench::with(&[
        (IGNORE, ".env\n"),
        ("boutique/opencollection.yml", "info:\n  name: Essai\n"),
    ]);
    let collection = Collection::open(&bench.path("boutique")).unwrap();
    collection.protect_dotenv().unwrap();
    assert_eq!(bench.text("boutique/.gitignore"), ".env\n");
}

/// Ni lu par Git, ni à nous : il reste tel quel, et le refus se dit.
#[test]
fn a_file_that_cannot_take_the_rule_is_left_alone() {
    let wide: Vec<u8> = "\u{feff}build\r\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let bench = Bench::new();
    bench.write(IGNORE, &wide);
    assert_eq!(code(bench.open().protect_dotenv()), Code::StoreWrite);
    assert_eq!(fs::read(bench.path(IGNORE)).unwrap(), wide);

    #[cfg(unix)]
    {
        let bench = Bench::new();
        bench.write("ailleurs", "à garder");
        std::os::unix::fs::symlink(bench.path("ailleurs"), bench.path(IGNORE)).unwrap();
        assert_eq!(code(bench.open().protect_dotenv()), Code::StoreWrite);
        assert_eq!(bench.text("ailleurs"), "à garder");
    }
}
