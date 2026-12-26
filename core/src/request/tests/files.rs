use super::*;
use std::fs;
use std::path::PathBuf;

/// `racine/collection` avec `dedans.txt`, et `racine/dehors/cle.txt`.
struct Folders {
    root: tempfile::TempDir,
}

impl Folders {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for folder in ["collection/sous", "dehors"] {
            fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        fs::write(root.path().join("collection/dedans.txt"), "dedans").unwrap();
        fs::write(root.path().join("dehors/cle.txt"), "clé").unwrap();
        // Même début de nom que la collection, mais un autre dossier.
        fs::create_dir(root.path().join("collection2")).unwrap();
        fs::write(root.path().join("collection2/a.txt"), "a").unwrap();
        Self { root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// Lien dans la collection. Windows distingue les liens de fichier, ici ceux qui ont une extension,
    /// des liens de dossier.
    fn link(&self, target: impl AsRef<Path>, name: &str) {
        let at = self.path("collection").join(name);
        // Windows ne suit pas une cible relative écrite avec « / ».
        #[cfg(windows)]
        let target = target.as_ref().to_str().unwrap().replace('/', "\\");
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, at).unwrap();
        #[cfg(windows)]
        if Path::new(name).extension().is_some() {
            std::os::windows::fs::symlink_file(target, at).unwrap();
        } else {
            std::os::windows::fs::symlink_dir(target, at).unwrap();
        }
    }

    /// Le même chemin dans un corps binaire et dans un champ multipart.
    fn cases(&self, path: &str) -> [Case; 2] {
        [
            json!({"type": "file", "data": [{"filePath": path, "contentType": "", "selected": true}]}),
            json!({"type": "multipart-form", "data": [{"name": "f", "type": "file", "value": [path]}]}),
        ]
        .map(|body| {
            let mut case = http(json!({"method": "POST", "body": body}));
            case.defaults = defaults(&self.path("collection"));
            case
        })
    }
}

#[test]
fn files_of_the_collection_are_accepted_however_written() {
    let folders = Folders::new();
    let absolute = folders.path("collection/dedans.txt");
    for path in [
        "dedans.txt",
        "sous/../dedans.txt",
        ".\\sous\\..\\dedans.txt",
        " dedans.txt ",
        absolute.to_str().unwrap(),
    ] {
        for case in folders.cases(path) {
            assert!(text(&case.ok().body).contains("dedans"), "{path}");
        }
    }
}

#[test]
fn files_outside_are_refused_until_they_are_allowed() {
    let folders = Folders::new();
    let target = folders.path("dehors/cle.txt");
    let absolute = target.to_str().unwrap().to_owned();
    let real = target.canonicalize().unwrap();
    for path in [
        "../dehors/cle.txt",
        "sous/../../dehors/cle.txt",
        "..\\dehors\\cle.txt",
        &absolute,
    ] {
        for mut case in folders.cases(path) {
            let error = case.error();
            assert_eq!(error.code, Code::RequestFileOutside, "{path}");
            // Le vrai fichier, pour que l'utilisateur sache ce qu'il autorise.
            assert_eq!(error.params["path"], crate::files::shown(&real));

            // Ni son dossier, ni un voisin : un `git pull` y ferait joindre un autre fichier.
            fs::write(folders.path("dehors/autre.txt"), "autre").unwrap();
            let others = ["absent", "dehors", "dehors/autre.txt"].map(|name| folders.path(name));
            case.defaults.allowed_files = [&others[..], &[PathBuf::new()]].concat();
            assert_eq!(case.code(), Code::RequestFileOutside, "{path}");

            // Le chemin réel, ou le texte que l'erreur en donne.
            for agreed in [real.clone(), crate::files::shown(&real).into()] {
                case.defaults.allowed_files = vec![agreed];
                assert!(text(&case.ok().body).contains("clé"), "{path}");
            }
        }
    }
    let [neighbour, _] = folders.cases("../collection2/a.txt");
    assert_eq!(neighbour.code(), Code::RequestFileOutside);
}

#[test]
fn a_link_does_not_leave_the_collection() {
    let folders = Folders::new();
    folders.link(folders.path("dehors/cle.txt"), "photo.png");
    folders.link(folders.path("dehors"), "images");
    folders.link(folders.path("collection/dedans.txt"), "lien.txt");
    let real = folders.path("dehors/cle.txt").canonicalize().unwrap();

    for path in ["photo.png", "images/cle.txt"] {
        for case in folders.cases(path) {
            let error = case.error();
            assert_eq!(error.code, Code::RequestFileOutside, "{path}");
            assert_eq!(error.params["path"], crate::files::shown(&real));
        }
    }
    for case in folders.cases("lien.txt") {
        assert!(text(&case.ok().body).contains("dedans"));
    }
}

/// « .. » se lit d'après l'écriture, comme dans Bruno (`path.join`) ; dans la cible d'un lien, comme le
/// système le lit.
#[test]
fn a_parent_folder_after_a_link_leads_to_the_same_file_as_elsewhere() {
    let folders = Folders::new();
    fs::create_dir(folders.path("collection/sous/profond")).unwrap();
    fs::write(folders.path("collection/sous/dedans.txt"), "autre").unwrap();
    folders.link("sous/profond", "x");
    folders.link("x/../dedans.txt", "relais.txt");
    for case in folders.cases("x/../dedans.txt") {
        let sent = text(&case.ok().body);
        assert!(sent.contains("dedans") && !sent.contains("autre"));
    }
    let opened = fs::read_to_string(folders.path("collection/relais.txt")).unwrap();
    for case in folders.cases("relais.txt") {
        assert!(text(&case.ok().body).contains(&opened), "{opened}");
    }
}

/// Windows lit `lien/sous/..` comme `lien`, qui n'est pas un lien de la collection.
#[test]
fn a_collection_opened_through_a_link_keeps_its_own_links() {
    let folders = Folders::new();
    folders.link("collection", "../lien");
    folders.link("../dedans.txt", "sous/relais.txt");
    for path in ["dedans.txt", "./dedans.txt", "sous/relais.txt"] {
        for mut case in folders.cases(path) {
            case.defaults.root = folders.path("lien");
            assert!(text(&case.ok().body).contains("dedans"), "{path}");
        }
    }
}

/// Joindre `//serveur/partage` suffit, sous Windows, à lui envoyer une preuve du mot de passe : la
/// réponse doit être la même que le serveur existe ou non, donc sans toucher au disque.
#[test]
fn network_path_is_refused_without_being_opened() {
    let folders = Folders::new();
    let shown = "//serveur.invalide/partage/a.txt";
    for (path, shown) in [
        ("\\\\serveur.invalide\\partage\\a.txt", shown),
        (shown, shown),
        // Autre écriture du même partage, que Windows lit sans la barre double.
        (
            "\\??\\UNC\\serveur.invalide\\partage\\a.txt",
            "/??/UNC/serveur.invalide/partage/a.txt",
        ),
    ] {
        for mut case in folders.cases(path) {
            // Une collection pas encore enregistrée n'a pas de dossier : un dossier vide n'autorise rien.
            for root in [folders.path("collection"), PathBuf::new()] {
                case.defaults.root = root;
                case.defaults.allowed_files =
                    vec![PathBuf::new(), "//serveur.invalide/partage".into()];
                let error = case.error();
                assert_eq!(error.code, Code::RequestFileOutside);
                assert_eq!(error.params["path"], shown);
            }
        }
    }
}

/// Une collection rangée sur un partage joint ses propres fichiers. Sous Windows, ce serait un accès au
/// réseau.
#[cfg(unix)]
#[test]
fn a_collection_on_a_share_can_open_its_own_files() {
    let folders = Folders::new();
    for mut case in folders.cases("//serveur.invalide/partage/a.txt") {
        case.defaults.root = "//serveur.invalide/partage".into();
        assert_eq!(case.code(), Code::RequestFileMissing);
    }
}

/// Un fichier réseau autorisé n'en autorise pas un autre par `..`.
#[test]
fn only_the_allowed_network_file_is_reached() {
    let folders = Folders::new();
    for mut case in folders.cases("//serveur.invalide/partage/../../autre.invalide/x") {
        case.defaults.allowed_files = vec![
            "//serveur.invalide/partage/x".into(),
            "//autre.invalide/y".into(),
        ];
        assert_eq!(case.code(), Code::RequestFileOutside);
    }
    // Autorisé, il est cherché : ici, il n'existe pas. Sous Windows, ce serait un accès au réseau.
    #[cfg(unix)]
    for allowed in [
        "//serveur.invalide/partage/x",
        // Tel que Windows le rend une fois les liens suivis.
        "\\\\?\\UNC\\Serveur.invalide\\partage\\x",
    ] {
        for mut case in folders.cases("//serveur.invalide/partage/x") {
            case.defaults.allowed_files = vec![allowed.into()];
            assert_eq!(case.code(), Code::RequestFileMissing);
        }
    }
}

/// Même règle quand c'est un lien livré avec la collection qui mène au serveur.
#[test]
fn a_link_to_a_network_path_is_refused_without_being_followed() {
    let folders = Folders::new();
    fs::create_dir(folders.path("collection/sous/profond")).unwrap();
    folders.link("//serveur.invalide/partage/a.txt", "photo.png");
    folders.link("//serveur.invalide/partage", "images");
    folders.link("sous/../photo.png", "relais.png");
    folders.link("sous/profond", "x");
    let detour = "x/../".repeat(100) + "photo.png";
    let real = folders.path("collection").canonicalize().unwrap();
    for path in [
        "photo.png",
        "images/a.txt",
        "sous/../relais.png",
        // Windows ouvre `photo.png` sans passer par `x` : contrôler `sous/photo.png` ne sert à rien.
        "x/../photo.png",
        "x\\..\\images\\a.txt",
        &detour,
    ] {
        for mut case in folders.cases(path) {
            for root in [folders.path("collection"), real.clone()] {
                case.defaults.root = root;
                let error = case.error();
                assert_eq!(error.code, Code::RequestFileOutside, "{path}");
                let shown = error.params["path"].replace('\\', "/");
                assert_eq!(shown, "//serveur.invalide/partage/a.txt");
            }
            // Autorisé, il est cherché. Sous Windows, ce serait un accès au réseau.
            #[cfg(unix)]
            {
                case.defaults.allowed_files = vec!["//serveur.invalide/partage/a.txt".into()];
                assert_eq!(case.code(), Code::RequestFileMissing, "{path}");
            }
        }
    }
}

#[test]
fn a_link_that_leads_to_itself_is_refused() {
    let folders = Folders::new();
    folders.link("boucle.png", "boucle.png");
    for case in folders.cases("boucle.png") {
        assert_eq!(case.code(), Code::RequestFileMissing);
    }
}

/// `.git/config` garde souvent un jeton, `.env` des mots de passe : une collection reçue d'un tiers
/// et ouverte à la racine de son dépôt ne doit pas les envoyer sans accord.
#[test]
fn hidden_files_of_the_collection_need_consent() {
    let folders = Folders::new();
    fs::create_dir_all(folders.path("collection/.git")).unwrap();
    for name in [".git/config", ".env", "sous/.netrc"] {
        fs::write(folders.path("collection").join(name), "clé").unwrap();
        for mut case in folders.cases(name) {
            assert_eq!(case.code(), Code::RequestFileOutside, "{name}");

            let real = folders.path("collection").join(name).canonicalize();
            case.defaults.allowed_files = vec![real.unwrap()];
            assert!(text(&case.ok().body).contains("clé"), "{name}");
        }
    }
}

/// L'accord vaut pour le fichier que l'utilisateur a lu : un lien mis depuis à sa place, ou à celle de son dossier, n'en profite pas.
#[test]
fn an_agreement_does_not_follow_a_link_put_there_since() {
    let folders = Folders::new();
    let hidden = folders.path("collection/.pieces");
    let file = hidden.join("cle.txt");
    fs::create_dir(&hidden).unwrap();
    fs::write(&file, "permis").unwrap();
    let agreed = file.canonicalize().unwrap();
    let cases = || {
        folders.cases(".pieces/cle.txt").map(|mut case| {
            case.defaults.allowed_files = vec![agreed.clone()];
            case
        })
    };
    for case in cases() {
        assert!(text(&case.ok().body).contains("permis"));
    }
    fs::remove_file(&file).unwrap();
    folders.link(folders.path("dehors/cle.txt"), ".pieces/cle.txt");
    for case in cases() {
        assert_eq!(case.code(), Code::RequestFileOutside, "fichier");
    }
    fs::remove_dir_all(&hidden).unwrap();
    folders.link(folders.path("dehors"), ".pieces");
    for case in cases() {
        assert_eq!(case.code(), Code::RequestFileOutside, "dossier");
    }
}

/// Coffre, réglages et brouillons d'une application portable, où qu'elle soit : aucun accord n'y change rien.
/// Le dossier de données ordinaire est essayé avec la commande, dans `cli/tests`.
#[test]
fn files_of_the_data_folder_are_never_sent() {
    let folders = Folders::new();
    for place in ["collection", "dehors"] {
        let data = folders.path(place).join("iamapi-data");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("coffre.bin"), "clé").unwrap();
    }
    folders.link("iamapi-data", "photos");
    for path in [
        "iamapi-data/coffre.bin",
        "photos/coffre.bin",
        "../dehors/iamapi-data/coffre.bin",
    ] {
        for mut case in folders.cases(path) {
            case.defaults.allowed_files = vec![folders.path("collection").join(path)];
            let error = case.error();
            assert_eq!(error.code, Code::RequestFileData, "{path}");
            assert!(error.params["path"].ends_with("coffre.bin"));
        }
    }
    for case in folders.cases("{{s}}/coffre.bin") {
        let error = case.secret("s", "iamapi-data").error();
        assert_eq!(error.to_string(), "request.file_data path={{s}}/coffre.bin");
    }
}

/// Une collection pas encore enregistrée, ou dont le dossier a disparu.
#[test]
fn an_allowed_file_does_not_depend_on_the_collection_folder() {
    let folders = Folders::new();
    let file = folders.path("collection/sous/joint.txt");
    fs::write(&file, "joint").unwrap();
    for root in [PathBuf::new(), folders.path("absente")] {
        for mut case in folders.cases(file.to_str().unwrap()) {
            case.defaults.root = root.clone();
            assert_eq!(case.code(), Code::RequestFileOutside);

            case.defaults.allowed_files = vec![file.canonicalize().unwrap()];
            assert!(text(&case.ok().body).contains("joint"));
        }
    }
}

#[test]
fn only_existing_regular_files_are_accepted() {
    let folders = Folders::new();
    for (path, code) in [
        ("absent.txt", Code::RequestFileMissing),
        ("sous", Code::RequestFileKind),
        ("", Code::RequestFileKind),
    ] {
        for case in folders.cases(path) {
            assert_eq!(case.code(), code, "{path}");
        }
    }
}

/// Aucun système n'ouvre un tel chemin : inutile d'y chercher un lien à chaque dossier.
#[test]
fn an_endless_path_is_given_up_at_once() {
    let folders = Folders::new();
    let [case, _] = folders.cases(&"dedans.txt/".repeat(400_000));

    assert_eq!(within_limit(move || case.code()), Code::RequestFileMissing);
}

#[cfg(target_os = "linux")]
#[test]
fn devices_and_sockets_are_refused() {
    let folders = Folders::new();
    let _socket = std::os::unix::net::UnixListener::bind(folders.path("collection/prise")).unwrap();
    for path in ["/dev/zero", "prise"] {
        for mut case in folders.cases(path) {
            case.defaults.allowed_files = vec!["/dev/zero".into()];
            assert_eq!(case.code(), Code::RequestFileKind, "{path}");
        }
    }
}

#[test]
fn error_shows_the_template_when_the_path_uses_a_secret() {
    let folders = Folders::new();
    for (path, code) in [
        ("../{{s}}/cle.txt", Code::RequestFileOutside),
        ("{{s}}/absent.txt", Code::RequestFileMissing),
        ("//{{s}}/cle.txt", Code::RequestFileOutside),
    ] {
        for case in folders.cases(path) {
            let error = case.secret("s", "dehors").error();
            assert_eq!(error.code, code);
            assert_eq!(error.params["path"], path);
        }
    }
}

/// L'envoi malgré une variable absente est possible : ce chemin non contrôlé ne doit rien lire.
#[cfg(unix)]
#[test]
fn incomplete_path_never_points_to_a_file() {
    let folders = Folders::new();
    fs::create_dir(folders.path("collection/{{x}}")).unwrap();
    for case in folders.cases("{{x}}/../../dehors/cle.txt") {
        let resolved = case.ok();
        assert_eq!(resolved.missing.len(), 1);
        let chunks = resolved.body.chunks().into_iter();
        let files: Vec<_> = chunks
            .filter_map(|chunk| match chunk {
                Chunk::File(file) => Some(file.path),
                Chunk::Bytes(_) => None,
            })
            .collect();
        assert_eq!(files, [PathBuf::new()]);
    }
}

/// L'interface montre le refus sous son champ : rang de la ligne, lignes désactivées comprises, et variante choisie.
#[test]
fn a_refused_file_says_which_entry_of_the_body_it_is() {
    let kept = json!({"name": "t", "type": "text", "value": "x"});
    let off = json!({"name": "a", "type": "file", "value": ["absent-0"], "disabled": true});
    let files = json!({"name": "f", "type": "file", "value": ["dedans.txt", "absent-1"]});
    let multipart = json!({"type": "multipart-form", "data": [kept, off, files]});
    let entry = |path: &str, selected: bool| json!({"filePath": path, "selected": selected});
    let binary =
        json!({"type": "file", "data": [entry("absent-2", false), entry("absent-3", true)]});
    let variants = json!([
        {"title": "un", "body": {"type": "none"}},
        {"title": "deux", "selected": true, "body": multipart},
    ]);
    let folders = Folders::new();
    for (body, field) in [
        (multipart.clone(), "/http/body/data/2/value/1"),
        (binary, "/http/body/data/1/filePath"),
        (variants, "/http/body/1/body/data/2/value/1"),
    ] {
        let mut case = http(json!({"method": "POST", "body": body}));
        case.defaults = defaults(&folders.path("collection"));
        let error = case.error();
        assert_eq!(error.code, Code::RequestFileMissing);
        assert_eq!(error.field.as_deref(), Some(field));
    }
}
