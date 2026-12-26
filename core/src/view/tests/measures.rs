//! Coût d'une vue et du masquage. Sur le worker, version optimisée, une minute au plus chacun :
//! `cargo test --release -p iamapi-core view::tests::measures -- --ignored --nocapture --test-threads=1`
//!
//! Chaque cas tourne dans son propre processus : son pic de mémoire ne doit rien aux autres. Pic lu sous Linux seulement.

use super::*;
use std::fmt::Write as _;
use std::io::{BufWriter, Write as _};
use std::time::Instant;

const PLAIN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
/// Signes que chaque encodeur écrit à sa façon : ceux qui coûtaient le plus.
const ODD: &str = "\"~*!'()/+ %\\$&,:@=?#[]";
/// Un octet chacun dans un en-tête, deux ou trois une fois lus dans un autre jeu de caractères.
const ACCENTS: &str = "°»±²³a´µ¶·¸1¹º¼½¾¿¡¢£¤";

/// Tirage reproductible.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap()
    }

    fn secrets(&mut self, alphabet: &str, count: usize, len: usize) -> Vec<Secret> {
        let alphabet: Vec<char> = alphabet.chars().collect();
        let mut text = || {
            (0..len)
                .map(|_| alphabet[self.next() % alphabet.len()])
                .collect::<String>()
        };
        (0..count).map(|_| Secret::new(text())).collect()
    }

    fn text(&mut self, is_escaped: bool, size: usize) -> String {
        let mut text = String::new();
        for id in 0.. {
            text.push_str(&self.record(id, is_escaped));
            if text.len() > size {
                break;
            }
        }
        text
    }

    fn record(&mut self, id: usize, is_escaped: bool) -> String {
        let [a, b, c] = [(); 3].map(|()| self.next() % 1000);
        let note = if is_escaped {
            r#"\"cité\" \u00e9t\u00e9 %C3%A9+a"#
        } else {
            "Texte simple, sans rien de spécial"
        };
        format!(
            r#"{{"id":{id},"actif":{},"nom":"Société Générale d'Études {id}","adresse":{{"rue":"{b} rue de l'Église","ville":"Saint-Étienne","position":{{"lat":45.{a:03},"lon":4.{c:03}}}}},"lignes":[{{"produit":"Clé à molette","prix":{b}.{:02}}},{{"produit":"Écrou","prix":0.10}}],"etiquettes":[],"note":"{note}"}}"#,
            a % 2 == 0,
            c % 100
        )
    }
}

fn kib(name: &str) -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix(name))
        .unwrap_or(": 0");
    line.split_whitespace()
        .nth(1)
        .map_or(0.0, |value| value.parse().unwrap())
}

/// Durée médiane de cinq essais, en ms, et mémoire ajoutée, en Mo.
fn measured<T>(mut run: impl FnMut() -> T) -> (T, String) {
    std::fs::write("/proc/self/clear_refs", "5").unwrap_or_default();
    let before = kib("VmHWM");
    let mut times: Vec<f64> = Vec::new();
    let mut last = None;
    for _ in 0..5 {
        drop(last.take());
        let start = Instant::now();
        last = Some(std::hint::black_box(run()));
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    let added = (kib("VmHWM") - before) * 1024.0 / 1e6;
    (
        last.unwrap(),
        format!("{:8.2} ms, +{added:.1} Mo", times[2]),
    )
}

/// Rejoue le test `name` dans un processus par cas ; dans celui-ci, rend le cas à mesurer.
fn case(name: &str, count: usize) -> Option<usize> {
    if let Ok(case) = std::env::var("IAMAPI_MESURE") {
        return case.parse().ok();
    }
    for case in 0..count {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([name, "--ignored", "--nocapture"])
            .env("IAMAPI_MESURE", case.to_string());
        let output = child.output().unwrap();
        assert!(output.status.success());
        let output = String::from_utf8(output.stdout).unwrap();
        output
            .lines()
            .filter(|line| line.contains(" ms,"))
            .for_each(|line| println!("{line}"));
    }
    None
}

#[test]
#[ignore = "mesure"]
fn views() {
    let Some(case) = case("measures::views", 6) else {
        return;
    };
    let (size, secrets) = ([10_000_000, 100_000_000][case / 3], [0, 5, 50][case % 3]);
    let name = format!("{} Mo, {secrets:2} secrets", size / 1_000_000);
    let folder = tempfile::tempdir().unwrap();
    let body = folder.path().join("corps");
    let mut dice = Dice(1);
    let secrets = dice.secrets(PLAIN, secrets, 32);
    write_body(&body, size, secrets.first(), &mut dice);
    let redactor = Redactor::new(&secrets);
    let wanted = Wanted {
        body: &body,
        content_type: None,
        kind: BodyKind::Json,
        format: ResponseFormat::Pretty,
        columns: 120,
        redactor: Some(&redactor),
        folder: folder.path(),
    };
    let stop = AtomicBool::new(false);
    let (mut view, cost) = measured(|| View::build(&wanted, &stop).unwrap());
    println!("{name} : construire la vue  {cost}");
    let summary = view.summary();
    assert!(summary.failure.is_none() && summary.masked != secrets.is_empty());
    let (_, cost) = measured(|| {
        let from = dice.next() * 7919 % (summary.rows - 100);
        assert_eq!(view.rows(from, 100).unwrap().len(), 100);
    });
    println!("{name} : 100 rangées        {cost}");
    // Replié puis rouvert : la seconde moitié ne coûte rien.
    let (_, cost) = measured(|| (view.fold(0).unwrap(), view.fold(0).unwrap()));
    println!("{name} : replier la racine  {cost}");
    for query in ["Société Générale d'Études 7777", "molette"] {
        let mut rank = 0;
        let (found, cost) = measured(|| {
            // Un texte différent à chaque fois : le précédent résultat est gardé.
            rank += 1;
            view.search(&query[..query.len() - rank % 2], 0).unwrap()
        });
        let found = found.map_or(0, |found| found.total);
        println!("{name} : {query:18.18} {cost}, {found} résultats");
    }
}

/// Ce que choisirait un serveur hostile : écrit la réponse `case` dans `body`, et rend son nom et ses secrets.
fn hostile_body(case: usize, body: &Path) -> (&'static str, Vec<Secret>) {
    let nested = (0..355).map(|more| Secret::new("a".repeat(4 + more)));
    // Un jeton d'un Mo, dont la réponse répète le début.
    let long = |start: &str| vec![Secret::new(start.repeat(1_000_000 / start.len()))];
    let repeated = |text: &str| text.repeat(40_000_000 / text.len());
    let (name, secrets, text) = match case {
        0 => (
            "355 cookies emboîtés, 40 Mo de « a »",
            nested.collect(),
            repeated("a"),
        ),
        1 => (
            "jeton d'un Mo de « a », 40 Mo de %61",
            long("a"),
            repeated("%61"),
        ),
        2 => (
            "jeton d'un Mo de « a », 40 Mo en base64",
            long("a"),
            repeated("YWFh"),
        ),
        3 => (
            "jeton d'un Mo accentué, 40 Mo mal annoncés",
            long("éa"),
            repeated("éa"),
        ),
        4 => {
            let mut dice = Dice(1);
            let secrets = dice.secrets(PLAIN, 1, 1_000_000);
            write_body(body, 100_000_000, secrets.first(), &mut dice);
            return ("jeton d'un Mo, 100 Mo de JSON", secrets);
        }
        _ => (
            "arrêt, 100 Mo et 20 000 crochets",
            nested.collect(),
            "[".repeat(20_000) + &" ".repeat(100_000_000),
        ),
    };
    std::fs::write(body, text).unwrap();
    (name, secrets)
}

#[test]
#[ignore = "mesure"]
fn hostile_views() {
    let Some(case) = case("measures::hostile_views", 6) else {
        return;
    };
    let folder = tempfile::tempdir().unwrap();
    let body = folder.path().join("corps");
    let (name, secrets) = hostile_body(case, &body);
    let redactor = Redactor::new(&secrets);
    let (kind, format) = if case == 5 { JSON } else { RAW };
    let wanted = Wanted {
        body: &body,
        content_type: (case == 3).then_some("text/plain; charset=x-user-defined"),
        kind,
        format,
        columns: 120,
        redactor: Some(&redactor),
        folder: folder.path(),
    };
    if case == 5 {
        println!("{name} : {:8.2} ms, au pire de cinq", slowest_stop(&wanted));
        return;
    }
    let stop = AtomicBool::new(false);
    let (_, cost) = measured(|| View::build(&wanted, &stop).unwrap());
    println!("{name} : {cost}");
}

/// Temps entre l'ordre d'arrêt et la fin de la construction, en ms.
fn slowest_stop(wanted: &Wanted) -> f64 {
    let delay = |_| {
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let building = scope.spawn(|| View::build(wanted, &stop).is_err());
            std::thread::sleep(std::time::Duration::from_millis(100));
            let start = Instant::now();
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(building.join().unwrap(), "déjà finie");
            start.elapsed().as_secs_f64() * 1e3
        })
    };
    (0..5).map(delay).fold(0.0, f64::max)
}

fn write_body(path: &Path, size: usize, secret: Option<&Secret>, dice: &mut Dice) {
    let mut out = BufWriter::new(std::fs::File::create(path).unwrap());
    let mut written = 0;
    for id in 0.. {
        let mut record = dice.record(id, false);
        if id % 1000 == 0 {
            write!(record, r#","{}""#, secret.map_or("rien", Secret::expose)).unwrap();
        }
        out.write_all(if id == 0 { b"[" } else { b"," }).unwrap();
        out.write_all(record.as_bytes()).unwrap();
        written += record.len() + 1;
        if written >= size {
            break;
        }
    }
    out.write_all(b"]").unwrap();
}

#[test]
#[ignore = "mesure"]
fn redaction() {
    const CASES: [(usize, usize, &str); 10] = [
        (1, 32, PLAIN),
        (5, 32, PLAIN),
        (50, 32, PLAIN),
        (1, 1300, ODD),
        // 64 Kio choisis par un serveur.
        (1, 65_536, ODD),
        (4096, 16, PLAIN),
        (16_384, 4, ODD),
        (2048, 32, ACCENTS),
        (8, 8000, ACCENTS),
        // `aaaa`, `aaaaa`… : chaque octet d'un texte de `a` en finit autant qu'il y en a.
        (355, 0, "a"),
    ];
    let Some(case) = case("measures::redaction", CASES.len()) else {
        return;
    };
    let (count, len, alphabet) = CASES[case];
    let signs = match alphabet {
        PLAIN => "lettres",
        ODD => "signes",
        ACCENTS => "accents",
        _ => "emboîtés",
    };
    let name = format!("{count:5} x {len:7} {signs:8}");
    let mut dice = Dice(1);
    let secrets = if len == 0 {
        let nested = (0..count).map(|more| Secret::new(alphabet.repeat(4 + more)));
        nested.collect()
    } else {
        dice.secrets(alphabet, count, len)
    };
    let (redactor, cost) = measured(|| Redactor::new(&secrets));
    println!("{name} : construction      {cost}");
    let (_, cost) = measured(|| redactor.for_charset(encoding_rs::GBK));
    println!("{name} : pour lire du gbk  {cost}");
    let mut texts = vec![
        ("simple", dice.text(false, 10_000_000)),
        ("échappé", dice.text(true, 10_000_000)),
    ];
    if len == 0 {
        texts.push(("hostile", alphabet.repeat(10_000_000)));
    }
    for (kind, text) in texts {
        let (_, cost) = measured(|| {
            let mut masking = redactor.redact_to(io::sink());
            masking.write_all(text.as_bytes()).unwrap();
            masking.finish().unwrap().1
        });
        println!("{name} : 10 Mo {kind:8}    {cost}");
    }
}
