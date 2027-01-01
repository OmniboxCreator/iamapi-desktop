//! Sur une vraie collection, dans un dossier temporaire.

use super::*;
use crate::series::shop::Shop;
use serde_json::json;

fn request(name: &str, seq: u32, tags: &str, rest: &str) -> String {
    format!(
        "info:\n  name: {name}\n  type: http\n  seq: {seq}\n  tags: {tags}\nhttp:\n  method: get\n  url: http://h/\n{rest}"
    )
}

fn scripted(kind: &str, code: &str) -> String {
    format!("runtime:\n  scripts:\n    - type: {kind}\n      code: {code}\n")
}

impl Shop {
    /// Dossiers et requêtes, étiquettes et tests : de quoi départager toutes les règles.
    fn full() -> Self {
        let folder = |tags: &str| format!("info:\n  name: D\n  type: folder\n  tags: {tags}\n");
        Self::new(&[
            ("z.yml", request("Première", 1, "[fumee]", "")),
            (
                "a.yml",
                request("Seconde", 2, "[]", &scripted("tests", "'1'")),
            ),
            ("api/folder.yml", folder("[api, lent]")),
            ("api/b.yml", request("B", 2, "[lent, fumee]", "")),
            ("api/c.yml", request("C", 1, "[]", "")),
            ("api/v2/folder.yml", folder("[v2]")),
            ("api/v2/d.yml", request("D", 1, "[danger]", "")),
            (
                "api/v2/page.yml",
                "info:\n  name: P\n  type: app\ncode: <p>\n".into(),
            ),
            ("environments/Recette.yml", "variables: []\n".into()),
        ])
    }

    fn found(&self, roots: &[&str], is_deep: bool, filter: &Filter) -> Result<Vec<Item>> {
        let roots: Vec<_> = roots.iter().map(|one| RelPath::new(one).unwrap()).collect();
        let tree = self.collection.tree().unwrap();
        Ok(items(self, &tree, &roots, is_deep, filter)?.0)
    }

    fn aside(&self, roots: &[&str], is_deep: bool) -> String {
        let roots: Vec<_> = roots.iter().map(|one| RelPath::new(one).unwrap()).collect();
        let tree = self.collection.tree().unwrap();
        let (_, aside) = items(self, &tree, &roots, is_deep, &Filter::default()).unwrap();
        let aside: Vec<_> = aside.iter().map(RelPath::as_str).collect();
        aside.join(" ")
    }

    fn paths(&self, roots: &[&str], is_deep: bool, filter: &Filter) -> String {
        let found = self.found(roots, is_deep, filter).unwrap();
        let paths = found
            .iter()
            .map(|one| one.path.as_str().trim_end_matches(".yml"));
        paths.collect::<Vec<_>>().join(" ")
    }
}

fn tagged(tags: &[&str], without: &[&str]) -> Filter {
    let owned = |tags: &[&str]| tags.iter().map(ToString::to_string).collect();
    Filter {
        tags: owned(tags),
        without: owned(without),
        tested_only: false,
    }
}

#[test]
fn requests_come_in_the_order_of_the_tree() {
    let shop = Shop::full();
    let every = Filter::default();
    let cases: [(&[&str], bool, &str); 9] = [
        (&[], true, "api/v2/d api/c api/b z a"),
        (&[""], true, "api/v2/d api/c api/b z a"),
        (&[], false, "z a"),
        (&["api"], true, "api/v2/d api/c api/b"),
        (&["api"], false, "api/c api/b"),
        (&["api/v2"], false, "api/v2/d"),
        // Ce que l'utilisateur a nommé garde son ordre, une fois chacun.
        (
            &["a.yml", "api", "api/b.yml", "z.yml"],
            true,
            "a api/v2/d api/c api/b z",
        ),
        (&["api/b.yml", "api"], true, "api/b api/v2/d api/c"),
        // Nommée, elle échouera en disant pourquoi.
        (&["api/v2/page.yml"], true, "api/v2/page"),
    ];
    for (roots, is_deep, expected) in cases {
        assert_eq!(shop.paths(roots, is_deep, &every), expected, "{roots:?}");
    }
}

/// Ce qui ne jouera pas se dit, une fois, sauf ce que l'utilisateur a nommé lui-même : cela joue.
#[test]
fn what_a_folder_leaves_out_is_told() {
    let shop = Shop::full();
    let cases: [(&[&str], bool, &str); 7] = [
        (&[], true, "api/v2/page.yml"),
        (&["api", "api/v2"], true, "api/v2/page.yml"),
        (&["api", "api/v2/page.yml"], true, ""),
        (&["a.yml"], false, ""),
        (&[], false, "api"),
        (&["api"], false, "api/v2"),
        (&["api", "api/v2"], false, "api/v2/page.yml"),
    ];
    for (roots, is_deep, expected) in cases {
        assert_eq!(shop.aside(roots, is_deep), expected, "{roots:?} {is_deep}");
    }
}

#[test]
fn a_request_shows_its_name_its_method_and_the_tags_above_it() {
    let shop = Shop::full();
    let found = shop.found(&["api/b.yml", "api/v2"], true, &Filter::default());
    let found = found.unwrap();
    let tags = |rank: usize| found[rank].tags.join(" ");
    assert_eq!((&*found[0].name, &*found[0].method), ("B", "get"));
    assert_eq!(
        (tags(0), tags(1)),
        ("lent fumee api".into(), "danger v2 api lent".into())
    );
}

#[test]
fn an_unknown_root_is_named() {
    for root in ["absente.yml", "ap", "environments/Recette.yml"] {
        let error = Shop::full().found(&["a.yml", root], true, &Filter::default());
        let expected = format!("series.absent path={root}");
        assert_eq!(error.unwrap_err().to_string(), expected);
    }
}

#[test]
fn a_tag_of_a_folder_counts_and_an_exclusion_wins() {
    let shop = Shop::full();
    for (tags, without, expected) in [
        (&["fumee"][..], &[][..], "api/b z"),
        (&["api"], &[], "api/v2/d api/c api/b"),
        (&["v2", "fumee"], &[], "api/v2/d api/b z"),
        (&["fumee"], &["lent"], "z"),
        (&[], &["lent"], "z a"),
        (&["Fumee"], &[], ""),
    ] {
        let filter = tagged(tags, without);
        assert_eq!(shop.paths(&[], true, &filter), expected, "{filter:?}");
    }
}

#[test]
fn tests_are_assertions_test_scripts_and_calls_to_test() {
    let check = |rest: &str| {
        let row = "expression: res.status\n      operator: eq\n      value: '200'";
        format!("runtime:\n  assertions:\n    - {row}\n{rest}")
    };
    let cases = [
        (String::new(), false),
        (check(""), true),
        (check("      disabled: true\n"), false),
        (scripted("tests", "expect(1).to.equal(1)"), true),
        (scripted("tests", "' '"), false),
        (scripted("after-response", "\"test('ok', () => {})\""), true),
        (scripted("before-request", "\"if (x) test('ok', f)\""), true),
        (scripted("after-response", "\"test  ('ok', f)\""), true),
        (scripted("after-response", "testing(1)"), false),
        (scripted("after-response", "latest(1)"), false),
        (scripted("after-response", "/a/.test(x)"), false),
        (scripted("after-response", "bru.setVar(1)"), false),
        (
            scripted("tests", "test()") + "      disabled: true\n",
            false,
        ),
    ];
    let only = Filter {
        tested_only: true,
        ..Filter::default()
    };
    for (rest, expected) in cases {
        let shop = Shop::new(&[("r.yml", request("R", 1, "[]", &rest))]);
        let found = shop.found(&[], true, &Filter::default()).unwrap();
        assert_eq!(found[0].is_tested, expected, "{rest}");
        let kept = shop.found(&[], true, &only).unwrap();
        assert_eq!(!kept.is_empty(), expected, "{rest}");
    }
}

/// Aucun filtre ne cache un fichier illisible : la série passerait pour complète. Il échouera quand son tour viendra.
#[test]
fn an_unreadable_file_stays_whatever_the_filter() {
    let shop = Shop::new(&[
        ("a.yml", request("A", 1, "[]", "")),
        ("casse.yml", "info: [\n".into()),
        ("compose.yml", "services: {}\n".into()),
        ("d/folder.yml", "info: [\n".into()),
        ("d/b.yml", request("B", 1, "[]", "")),
    ]);
    for filter in [
        tagged(&["fumee"], &[]),
        Filter {
            tested_only: true,
            ..Filter::default()
        },
    ] {
        assert_eq!(shop.paths(&[], true, &filter), "d/b casse compose");
    }
    let found = shop.found(&["casse.yml"], true, &Filter::default());
    let found = found.unwrap();
    assert_eq!((&*found[0].name, &*found[0].method), ("casse", ""));
}

/// Un dossier illisible n'est pas un dossier vide.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_stays_in_the_series() {
    let shop = Shop::new(&[("a.yml", request("A", 1, "[]", ""))]);
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), shop.dir.path().join("ailleurs")).unwrap();
    std::fs::create_dir(shop.dir.path().join("vide")).unwrap();
    for roots in [&[][..], &["ailleurs", "a.yml"]] {
        let paths = shop.paths(roots, true, &tagged(&[], &["lent"]));
        assert_eq!(paths, "ailleurs a");
    }
}

/// `tags: danger` au lieu de `tags: [danger]` : la requête à écarter jouerait.
#[test]
fn unreadable_tags_refuse_a_filter_by_tags() {
    let folder = "info:\n  name: D\n  tags: danger\n".to_owned();
    for (path, text) in [
        ("d/r.yml", request("R", 1, "danger", "")),
        ("d/folder.yml", folder),
    ] {
        let shop = Shop::new(&[("d/a.yml", request("A", 1, "[]", "")), (path, text)]);
        let error = shop.found(&[], true, &tagged(&[], &["danger"]));
        let expected = format!("run.field field=/info/tags path={path}");
        assert_eq!(error.unwrap_err().to_string(), expected);
        assert!(shop.found(&[], true, &Filter::default()).is_ok());
    }
}

/// L'application joue ce que l'utilisateur a sous les yeux, enregistré ou non.
#[test]
fn drafts_come_before_files() {
    let mut shop = Shop::full();
    let draft = json!({
        "info": {"name": "Changée", "type": "http", "tags": ["neuve"]},
        "http": {"method": "DELETE", "url": "http://h/"}
    });
    shop.drafts.insert("a.yml", draft);
    let found = shop.found(&[], true, &tagged(&["neuve"], &[])).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((&*found[0].name, &*found[0].method), ("Changée", "DELETE"));
}
