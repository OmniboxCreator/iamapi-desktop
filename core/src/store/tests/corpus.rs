//! Critères de la phase 1, mesurés à travers [`Collection`] sur de vrais fichiers de Bruno.

use super::*;
use crate::yaml::tests::{ops, sweep};
use std::collections::BTreeMap;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/collections")
}

/// Tous les fichiers YAML d'un dossier.
fn yaml_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "yml") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

#[derive(Debug, Default)]
struct Counts {
    edits: usize,
    /// Modifications d'une valeur : une seule ligne change.
    one_line: usize,
    /// Modifications d'une valeur qui touchent plus d'une ligne.
    several_lines: Vec<String>,
    /// Retour exact dans la même session.
    same_session: usize,
    /// Retour exact, collection rouverte entre les deux gestes.
    reopened: usize,
    /// A et B changés, A remis : `partial_exact` fois, il ne reste que la modification de B.
    partial: usize,
    partial_exact: usize,
    reopened_gaps: Gaps,
    partial_gaps: Gaps,
}

/// Retours inexacts, par sorte de modification : leur nombre et les premières lignes du premier écart,
/// attendues puis obtenues.
type Gaps = BTreeMap<&'static str, (usize, [String; 2])>;

fn note(gaps: &mut Gaps, edit: &ops::Op, expected: &str, found: &str) {
    let gap = gaps.entry(edit.name).or_default();
    gap.0 += 1;
    if gap.0 == 1 {
        let same = expected
            .lines()
            .zip(found.lines())
            .take_while(|(a, b)| a == b)
            .count();
        let end = |text: &str| {
            text.lines()
                .skip(same)
                .take(3)
                .collect::<Vec<_>>()
                .join(" / ")
        };
        gap.1 = [end(expected), end(found)];
    }
}

fn changed_lines(before: &str, after: &str) -> usize {
    let [before, after] = [before, after].map(|text| text.split('\n').collect::<Vec<_>>());
    assert_eq!(before.len(), after.len(), "nombre de lignes");
    before.iter().zip(&after).filter(|(a, b)| a != b).count()
}

struct File<'t> {
    name: &'t str,
    text: &'t str,
    value: Value,
    bench: Bench,
}

impl File<'_> {
    /// Enregistre chaque objet l'un après l'autre et rend le texte final. `reopen` : une session par geste.
    fn play(&self, steps: &[&Value], reopen: bool, context: &ops::Op) -> Vec<String> {
        let path = rel("f.yml");
        let mut collection = self.bench.open();
        let mut hash = collection.read(&path).unwrap().hash;
        let mut texts = Vec::new();
        for wanted in steps {
            if reopen {
                collection = self.bench.open();
            }
            match collection.save(&path, Some(hash), wanted) {
                Ok(Saved::Written(now)) => hash = now.hash,
                Ok(Saved::Unchanged) => {}
                other => panic!(
                    "{} {} {:?} : {other:?}",
                    self.name, context.name, context.path
                ),
            }
            texts.push(self.bench.text("f.yml"));
        }
        self.bench.write("f.yml", self.text);
        texts
    }
}

/// Joue une modification sur `stride`.
fn measure(files: &[(String, String)], stride: usize) -> Counts {
    let mut counts = Counts::default();
    for (name, text) in files {
        let bench = Bench::new();
        bench.write("f.yml", text);
        let file = File {
            name,
            text,
            value: yaml::parse(text).unwrap(),
            bench,
        };
        let edits = ops::all(&file.value);
        for (rank, edit) in edits.iter().enumerate().step_by(stride) {
            measure_edit(&file, edit, &mut counts);
            // B : la prochaine modification d'une valeur qui ne touche pas à ce que A a changé.
            let others = edits.iter().cycle().skip(rank + 1).take(edits.len() - 1);
            let mut others = others.filter(|b| b.is_one_line() && !b.path.starts_with(&edit.path));
            if let Some(other) = others.next() {
                measure_partial(&file, edit, other, &mut counts);
            }
        }
    }
    counts
}

fn measure_edit(file: &File, edit: &ops::Op, counts: &mut Counts) {
    let wanted = edit.apply(&file.value);
    let context = || format!("{} {} {:?}", file.name, edit.name, edit.path);
    let texts = file.play(&[&wanted, &file.value], false, edit);
    counts.edits += 1;
    if edit.is_one_line() && changed_lines(file.text, &texts[0]) == 1 {
        counts.one_line += 1;
    } else if edit.is_one_line() {
        counts.several_lines.push(context());
    }
    assert_eq!(texts[1], file.text, "retour, {}", context());
    counts.same_session += 1;
    let back = &file.play(&[&wanted, &file.value], true, edit)[1];
    if back == file.text {
        counts.reopened += 1;
    } else {
        note(&mut counts.reopened_gaps, edit, file.text, back);
    }
}

fn measure_partial(file: &File, a: &ops::Op, b: &ops::Op, counts: &mut Counts) {
    let only_b = b.apply(&file.value);
    let steps = [
        &a.apply(&file.value),
        &b.apply(&a.apply(&file.value)),
        &only_b,
    ];
    let last = file.play(&steps, false, a).pop().unwrap();
    counts.partial += 1;
    let expected = yaml::patch(file.text, &only_b).unwrap();
    if last == expected {
        counts.partial_exact += 1;
    } else {
        note(&mut counts.partial_gaps, a, &expected, &last);
    }
}

/// Critères (a) et (b). Leur sortie est montrée même en cas de succès : voir `.config/nextest.toml`.
///
/// Fichiers écrits par Bruno : même sans mémoire, le retour est exact. Une modification sur 11 ; toutes avec
/// `IAMAPI_TEST_FULL`, soit 7 460 et 30 secondes en version optimisée.
#[test]
fn a_value_put_back_restores_the_files_of_our_corpus() {
    let read = |path: PathBuf| {
        let text = fs::read_to_string(&path).unwrap();
        (path.display().to_string(), text)
    };
    let files: Vec<_> = yaml_files(&fixtures()).into_iter().map(read).collect();
    let is_full = std::env::var_os("IAMAPI_TEST_FULL").is_some();
    let counts = measure(&files, if is_full { 1 } else { 11 });
    println!("fixtures, {} fichiers : {counts:#?}", files.len());
    assert_eq!(files.len(), 86);
    assert!(counts.edits > 600, "exemples trop pauvres");
    assert_eq!(counts.reopened, counts.edits);
    assert_eq!(counts.partial_exact, counts.partial);
    // La ligne retouchée est la dernière, vide : l'en-tête du bloc change avec elle, de `|+` en `|`.
    let is_body = |edit: &String| edit.contains("retoucher une ligne de corps");
    assert!(counts.several_lines.len() <= 2 && counts.several_lines.iter().all(is_body));
}

#[test]
fn a_value_put_back_restores_the_files_of_the_bruno_corpus() {
    let files = sweep::corpus();
    let counts = measure(&files, 1);
    println!("corpus Bruno, {} fichiers : {counts:#?}", files.len());
    assert_eq!(counts.edits, 2_201);
    assert!(counts.several_lines.is_empty());
    // Les écarts sont tous de présentation : des guillemets que Bruno ne mettrait pas, un `null` implicite.
    assert!(counts.reopened >= 2_075, "moins bien que `yaml` seul");
}

/// Sortie de Git dans ce dossier, avec une identité d'essai. `None` : Git n'est pas installé.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    for setting in [
        "user.name=essai",
        "user.email=essai@exemple.test",
        "core.autocrlf=false",
    ] {
        command.args(["-c", setting]);
    }
    let output = command.args(args).current_dir(dir).output().ok()?;
    let refused = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{refused}");
    Some(String::from_utf8(output.stdout).unwrap())
}

/// Lit tout, puis enregistre chaque fichier tel qu'il est. Rend le nombre de fichiers.
fn save_unchanged(root: &Path) -> usize {
    let collection = Collection::open(root).unwrap();
    collection.tree().unwrap();
    let files = yaml_files(root);
    for file in &files {
        let path = file.strip_prefix(root).unwrap().to_str().unwrap();
        let path = rel(&path.replace('\\', "/"));
        let state = collection.read(&path).unwrap();
        let saved = collection.save(&path, Some(state.hash), &state.value);
        assert!(matches!(saved, Ok(Saved::Unchanged)), "{path}");
    }
    files.len()
}

/// Critère (e) : ouvrir, lire tout l'arbre et tout enregistrer sans changement ne laisse aucune trace.
#[test]
fn reading_and_saving_unchanged_collections_leaves_git_clean() {
    let bench = Bench::with(&[]);
    let root = bench.dir.path();
    copy(&fixtures(), root);
    let has_git = git(root, &["init", "--quiet"]).is_some();
    assert!(has_git || cfg!(windows), "git est nécessaire ici");
    if has_git {
        git(root, &["add", "."]);
        git(root, &["commit", "--quiet", "--message", "départ"]);
    }
    let before = bench.files();

    let collections = ["boutique", "minimale", "protocoles", "serialiseur"];
    let saved: usize = collections
        .map(|name| save_unchanged(&bench.path(name)))
        .iter()
        .sum();

    assert_eq!(
        (saved, bench.files() == before),
        (86, true),
        "contenu et dates"
    );
    if has_git {
        assert_eq!(
            git(root, &["status", "--porcelain", "--ignored"]).unwrap(),
            ""
        );
        println!("git status vide après la lecture et l'enregistrement de {saved} fichiers");
    } else {
        println!("git absent : contenus et dates comparés, git status non lancé");
    }
}

/// Fichiers au maximum d'imbrication accepté : en bloc, en ligne, dans une requête, et dans deux éléments
/// voisins d'une liste, que la retouche doit comparer entre eux.
fn deepest() -> [String; 5] {
    let levels = yaml::MAX_DEPTH;
    let block = (0..levels).map(|level| format!("{}a:\n", " ".repeat(level)));
    let block = block.collect::<String>();
    let request = "info:\n  type: http\nhttp:\n  body: ";
    let nested = |levels: usize, text: &str| {
        format!("{}{text}{}", "{a: ".repeat(levels), "}".repeat(levels))
    };
    [
        format!("{block}{}fin\n", " ".repeat(levels)),
        format!("{}fin\n", "- ".repeat(levels)),
        format!("{}fin{}\n", "[".repeat(levels), "]".repeat(levels)),
        format!("{request}{}\n", nested(levels - 2, "fin")),
        format!(
            "- {}\n- {}\n",
            nested(levels - 1, "x"),
            nested(levels - 1, "fin")
        ),
    ]
}

fn replace_last(value: &mut Value, new: &str) {
    let mut last = value;
    loop {
        last = match last {
            Value::Array(items) => items.last_mut().unwrap(),
            Value::Object(map) => map.values_mut().last().unwrap(),
            _ => break,
        };
    }
    *last = json!(new);
}

/// Critère (d). Un débordement arrête tout le processus de test.
fn save_the_deepest_files(stack: usize) {
    let work = || {
        for text in deepest() {
            let bench = Bench::new();
            bench.write("a.yml", &text);
            let (collection, path) = (bench.open(), rel("a.yml"));
            assert_eq!(collection.tree().unwrap().items.len(), 1);
            let before = collection.read(&path).unwrap();
            let mut wanted = before.value.clone();
            replace_last(&mut wanted, "neuf");
            let now = written(collection.save(&path, Some(before.hash), &wanted));
            assert_eq!(bench.text("a.yml"), text.replace("fin", "neuf"));
            // Tout retirer, tout réécrire, puis retrouver le texte d'avant.
            let empty = written(bench.open().save(&path, Some(now.hash), &json!({ "a": 1 })));
            let full = written(bench.open().save(&path, Some(empty.hash), &wanted));
            assert!(yaml::same(&full.value, &wanted));
            written(collection.save_text(&path, Some(full.hash), &text));
            assert_eq!(collection.read(&path).unwrap().hash, before.hash);
        }
    };
    let thread = std::thread::Builder::new().stack_size(stack).spawn(work);
    thread.unwrap().join().unwrap();
}

#[test]
fn the_deepest_file_fits_in_a_stack_of_one_mebibyte() {
    save_the_deepest_files(1 << 20);
}

/// Marge du critère (d) : `IAMAPI_TEST_STACK`, en Kio.
#[test]
#[ignore = "mesure, déborde si la pile est trop petite"]
fn measures_the_stack() {
    let size: usize = std::env::var("IAMAPI_TEST_STACK").unwrap().parse().unwrap();
    save_the_deepest_files(size << 10);
    println!("{size} Kio suffisent");
}
