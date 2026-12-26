//! Le dossier de données sous Windows : à l'utilisateur seul, quoi qu'il lui soit arrivé.

use super::bench::*;
use crate::data::DataDir;
use std::fs;
use std::path::Path;
use std::process::Command;

fn icacls(path: &Path, args: &[&str]) -> String {
    let done = Command::new("icacls").arg(path).args(args).output();
    let done = done.unwrap();
    assert!(done.status.success() && done.stderr.is_empty(), "{done:?}");
    String::from_utf8_lossy(&done.stdout).into_owned()
}

/// Une ligne par compte, quelle que soit la langue du poste. « (I) » : hérité du parent.
fn rights(path: &Path) -> Vec<String> {
    let text = icacls(path, &[]);
    let lines = text.lines().filter(|line| line.contains(":("));
    lines.map(str::to_owned).collect()
}

fn share(path: &Path, right: &str) {
    icacls(path, &["/grant", &format!("*S-1-1-0:{right}")]);
}

/// Un seul compte pour le dossier, sans héritage, et pour ce fichier.
fn assert_private(data: &Path, file: &Path, step: &str) {
    let (folder, inside) = (rights(data), rights(file));
    assert!(
        folder.len() == 1 && !folder[0].contains("(I)"),
        "{step} : {folder:?}"
    );
    assert_eq!(inside.len(), 1, "{step} : {inside:?}");
}

/// Partagé à la main avec « Tout le monde », puis remis à sa place depuis une sauvegarde.
#[test]
fn the_data_folder_is_private_whatever_happened_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("données");
    fs::create_dir(&data).unwrap();
    let file = data.join("iamapi.sqlite");
    fs::write(&file, "").unwrap();
    share(&data, "(OI)(CI)RX");
    share(&file, "R");
    assert_eq!(DataDir::open(&data).unwrap().shared, None);
    assert_private(&data, &file, "premier démarrage");

    let backup = dir.path().join("sauvegarde");
    copy(&data, &backup);
    fs::remove_dir_all(&data).unwrap();
    copy(&backup, &data);
    assert_ne!(rights(&data).len(), 1, "les droits du parent");
    assert_eq!(DataDir::open(&data).unwrap().check(), None);
    assert_private(&data, &file, "remis à sa place");

    share(&data, "(OI)(CI)RX");
    assert_eq!(DataDir::open(&data).unwrap().check(), None);
    assert_private(&data, &file, "partagé ensuite");
}

/// Un fichier créé par un administrateur, ou fermé par quelqu'un. Le dossier, privé jusque-là, ne s'ouvre pas pour autant,
/// et l'échec se dit à chaque démarrage tant qu'il dure.
#[test]
fn a_file_that_refuses_never_opens_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (old, data) = (dir.path().join("ancien"), dir.path().join("données"));
    assert_eq!(DataDir::open(&old).unwrap().shared, None);
    fs::create_dir(old.join("reponses")).unwrap();
    for name in ["iamapi.sqlite", "reponses/corps.txt"] {
        fs::write(old.join(name), "").unwrap();
    }
    // « Droits du propriétaire » : lui non plus ne peut plus les changer.
    let only_read = ["/inheritance:r", "/grant:r", "*S-1-3-4:(R)"];
    icacls(&old.join("reponses/corps.txt"), &only_read);
    super::bench::rename(&old, &data);

    let file = data.join("iamapi.sqlite");
    let code = |shared: Option<crate::api::Failure>| shared.map(|failure| failure.code);
    let told = Some("ui.data_shared".to_owned());
    for step in ["déplacé", "relancé"] {
        assert_eq!(code(DataDir::open(&data).unwrap().shared), told, "{step}");
        assert_private(&data, &file, step);
    }
    fs::remove_file(data.join("reponses/corps.txt")).unwrap();
    assert_eq!(DataDir::open(&data).unwrap().shared, None);

    // Même chose au même endroit, l'héritage remis à la main : c'est alors `check` qui le voit.
    fs::write(data.join("reponses/corps.txt"), "").unwrap();
    icacls(&data.join("reponses/corps.txt"), &only_read);
    icacls(&data, &["/inheritance:e"]);
    assert_ne!(rights(&data).len(), 1);
    let opened = DataDir::open(&data).unwrap();
    assert_eq!(
        (code(opened.check()), &opened.shared),
        (told.clone(), &None)
    );
    assert_private(&data, &file, "hérité");
    drop(opened);
    let opened = DataDir::open(&data).unwrap();
    let said = opened.shared.clone().or(opened.check());
    assert_eq!(code(said), told, "dit une seule fois, puis oublié");
}
