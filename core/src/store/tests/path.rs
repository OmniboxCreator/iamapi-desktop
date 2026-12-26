use super::*;

#[test]
fn a_path_that_leaves_the_folder_is_refused() {
    for path in [
        "..",
        "../a.yml",
        "a/../../b.yml",
        "a/../b.yml",
        "./a.yml",
        ".",
        "/etc/passwd",
        "/",
        "//serveur/partage/a.yml",
        "a//b.yml",
        "a/",
        "a/.",
    ] {
        assert_eq!(code(RelPath::new(path)), Code::StoreOutside, "{path}");
    }
}

/// Les règles de Windows valent aussi sous Linux : une collection se partage.
#[test]
fn a_name_that_windows_would_read_otherwise_is_refused() {
    for path in [
        "C:/a.yml",
        "C:a.yml",
        r"C:\a.yml",
        r"\a.yml",
        r"\\serveur\partage\a.yml",
        r"\\?\C:\a.yml",
        r"\\.\PhysicalDrive0",
        r"a\..\..\b.yml",
        "a.yml:x",
        "a.yml::$DATA",
        "a:b/c.yml",
        "a.yml.",
        "a.yml ",
        "a./b.yml",
        "a /b.yml",
        "... ",
        ".. /a.yml",
        "a.yml\0",
        "CON",
        "con.yml",
        "Aux.a.yml",
        "nul .yml",
        "PRN",
        "com1.yml",
        "LPT9",
        "COM¹.yml",
        "dossier/NUL/a.yml",
        "conin$",
        "CONOUT$.yml",
    ] {
        assert_eq!(code(RelPath::new(path)), Code::StoreName, "{path}");
    }
}

#[test]
fn an_ordinary_name_is_accepted() {
    for path in [
        "",
        "a.yml",
        "Étage 1/Étage 2 – à côté/Requête n° 3.yml",
        "..a.yml",
        "a..b.yml",
        ".caché/a.yml",
        "console.yml",
        "com.yml",
        "com10.yml",
        "COM0.yml",
        "lpt.yml",
        "auxiliaire.yml",
        "Combien ?.yml",
        "🐶.yml",
        "a,b;c=(d)[e]{f}.yml",
        " a.yml",
    ] {
        assert_eq!(RelPath::new(path).unwrap().as_str(), path);
    }
}

#[test]
fn a_path_knows_its_folder_and_its_name() {
    let path = rel("a/b/c.yml");
    assert_eq!(
        (path.parent(), path.name(), path.depth()),
        (rel("a/b"), "c.yml", 3)
    );
    let root = RelPath::default();
    assert_eq!(
        (rel("c.yml").parent(), root.parent(), root.depth()),
        (root.clone(), root, 0)
    );
}
