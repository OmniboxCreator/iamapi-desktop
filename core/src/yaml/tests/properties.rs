//! Tests par propriétés : 256 tirages chacune, ou `YAML_TEST_SECONDS` secondes de tirages.

use super::*;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use std::cell::Cell;
use std::time::{Duration, Instant};

const MAX_RECORDS: usize = 40_000;

/// Égalité aux nombres près : 1 et 1.0 sont le même nombre pour JavaScript.
fn normal(value: &Value) -> Value {
    match value {
        Value::Number(n) => json!(n.as_f64()),
        Value::Array(items) => items.iter().map(normal).collect(),
        Value::Object(map) => {
            let mut pairs: Vec<_> = map.iter().map(|(k, v)| (k.clone(), normal(v))).collect();
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(pairs.into_iter().collect())
        }
        other => other.clone(),
    }
}

/// Note un texte, la valeur attendue et, pour une modification, le texte de départ.
type Record<'r> = dyn Fn(&str, &Value, Option<&str>) + 'r;

type Outcome = std::result::Result<(), TestCaseError>;

/// Un lot de tirages, puis d'autres jusqu'à épuisement du temps demandé.
fn run<S: Strategy>(name: &str, strategy: &S, test: impl Fn(S::Value, &Record) -> Outcome) {
    let seconds = std::env::var("YAML_TEST_SECONDS").map_or(0, |s| s.parse().unwrap());
    let (output, kept) = (Output::open(name), Cell::new(0));
    let record = |text: &str, value: &Value, before: Option<&str>| {
        if kept.replace(kept.get() + 1) < MAX_RECORDS {
            output.write(|| json!({ "text": text, "value": value, "before": before }));
        }
    };
    let config = Config {
        failure_persistence: None,
        max_shrink_iters: 20_000,
        ..Config::default()
    };
    let (start, mut cases) = (Instant::now(), 0);
    while cases == 0 || start.elapsed() < Duration::from_secs(seconds) {
        let result = TestRunner::new(config.clone()).run(strategy, |input| test(input, &record));
        if let Err(e) = result {
            panic!("{name}, après {cases} cas : {e}");
        }
        cases += config.cases;
    }
    println!("{name} : {cases} cas en {} s", start.elapsed().as_secs());
}

fn check(is_true: bool, why: impl FnOnce() -> String) -> Outcome {
    if is_true {
        Ok(())
    } else {
        Err(TestCaseError::fail(why()))
    }
}

fn accept(result: Result<String>, context: &str) -> std::result::Result<String, TestCaseError> {
    result.map_err(|e| TestCaseError::fail(format!("refusé : {e}\n{context:?}")))
}

/// Une à trois modifications tirées au sort, et si elles n'enlèvent rien.
fn change(value: &Value, picks: &[u16]) -> (Value, bool) {
    let mut only_adds = true;
    let wanted = picks.iter().fold(value.clone(), |value, pick| {
        let ops = ops::all(&value);
        let Some(op) = ops.get(usize::from(*pick) % ops.len().max(1)) else {
            return value;
        };
        only_adds &= matches!(
            op.act,
            ops::Act::Insert(..) | ops::Act::PutKey(..) | ops::Act::Move(..)
        );
        op.apply(&value)
    });
    (wanted, only_adds)
}

/// Lignes du texte de départ, fin de ligne comprise, absentes du texte modifié. Devant un bloc neuf, une
/// ligne blanche peut être retirée, et le retrait d'un commentaire passer de tabulations en espaces.
fn lost_lines(before: &str, after: &str) -> usize {
    let mut left: Vec<&str> = after.split_inclusive('\n').collect();
    let bare = |line: &str| line.trim_start_matches([' ', '\t']).to_owned();
    let is_kept =
        |line: &str, l: &str| l == line || line.starts_with('\t') && bare(l) == bare(line);
    let is_lost = |line: &&str| match left.iter().position(|l| is_kept(line, l)) {
        Some(at) => {
            left.swap_remove(at);
            false
        }
        None => !line.trim().is_empty(),
    };
    before.split_inclusive('\n').filter(is_lost).count()
}

/// Lignes que cette modification a le droit de réécrire : la sienne pour une valeur d'une ligne ; pour un
/// ajout, celle d'une collection en ligne ou vide, et la dernière du fichier quand elle n'est pas finie.
fn allowed_losses(value: &Value, pick: u16) -> Option<usize> {
    let ops = ops::all(value);
    let op = ops.get(usize::from(pick) % ops.len().max(1))?;
    match &op.act {
        ops::Act::Insert(..) | ops::Act::PutKey(..) => Some(2),
        ops::Act::Set(Value::String(text)) if op.name == "retoucher une ligne de corps" => {
            // Sur une ligne faite de blancs, les échappements inhabituels des voisines (`\x20`) sont normalisés.
            let is_blank_line = text.split('\n').any(|line| line.trim() == "// retouche");
            (!is_blank_line).then_some(1)
        }
        _ if ["nombre (seq)", "booléen"].contains(&op.name) => Some(1),
        _ => None,
    }
}

#[test]
fn reads_back_what_it_writes() {
    run("lire-ecrire", &values::value(), |value, record| {
        let text = accept(emit(&value), "")?;
        record(&text, &value, None);
        check(normal(&parse(&text).unwrap()) == normal(&value), || text)
    });
}

#[test]
fn edits_text_in_any_style() {
    let input = (
        values::object(),
        prop::collection::vec(any::<u8>(), 8..64),
        prop::collection::vec(any::<u16>(), 1..4),
    );
    run("tout-style", &input, |(value, choices, picks), record| {
        let text = styled::write(&value, &choices);
        let read =
            parse(&text).map_err(|e| TestCaseError::fail(format!("générateur : {e}\n{text}")))?;
        check(normal(&read) == normal(&value), || {
            format!("lecture\n{text:?}\n{read}")
        })?;
        check(patch(&text, &value).unwrap() == text, || {
            format!("changé sans raison\n{text}")
        })?;
        let (wanted, only_adds) = change(&value, &picks);
        let edited = accept(patch(&text, &wanted), &format!("{text}\n=> {wanted}"))?;
        record(&edited, &wanted, Some(&text));
        check(normal(&parse(&edited).unwrap()) == normal(&wanted), || {
            edited.clone()
        })?;
        let lines = lost_lines(&text, &edited);
        let limit = if picks.len() > 1 {
            None
        } else {
            allowed_losses(&value, picks[0])
        };
        check(limit.is_none_or(|limit| lines <= limit), || {
            format!("{lines} lignes étrangères touchées\n{text}\n---\n{edited}")
        })?;
        // Chaque commentaire est numéroté : aucun ne doit disparaître d'un ajout ou d'un déplacement seul.
        let comments = |t: &str| (1..200).filter(|i| t.contains(&format!("# c{i}é"))).count();
        check(
            !only_adds || picks.len() > 1 || comments(&edited) == comments(&text),
            || format!("commentaire perdu\n{text}\n---\n{edited}"),
        )
    });
}

#[test]
fn undoes_any_edit_of_a_file_written_by_bruno() {
    let input = (values::object(), any::<u16>());
    run("retour-exact", &input, |(value, pick), _| {
        let text = accept(emit(&value), "")?;
        let (wanted, _) = change(&value, &[pick]);
        let edited = accept(patch(&text, &wanted), &format!("{text}\n=> {wanted}"))?;
        let back = accept(patch(&edited, &value), &edited)?;
        check(back == text, || {
            format!("{text}\n--- modifié\n{edited}\n--- retour\n{back}")
        })
    });
}

/// Morceaux de syntaxe insérés n'importe où dans de vrais fichiers.
#[rustfmt::skip]
const SHARDS: &[&str] = &[
    "\n", "\r\n", "\r", " ", "  ", "\t", "-", "- ", ":", ": ", "? ", "#", " # x", "|", "|-\n", ">+\n", "|2",
    "'", "\"", "\\", "{", "}", "[", "]", ",", "&a ", "*a", "!!str ", "!x ", "<<: ", "---\n", "...\n",
    "%YAML 1.1\n", "\u{feff}", "\0", "é", "\u{2028}", "\u{85}", "~", "a: 1\n",
];

/// Exemples et corpus, avec zéro à quatre morceaux de syntaxe à la place de quelques caractères.
fn mutilated_file() -> impl Strategy<Value = String> {
    let files = cases::all().into_iter().chain(sweep::corpus());
    let texts: Vec<String> = files.map(|(_, text)| text).collect();
    let mutation = (
        any::<prop::sample::Index>(),
        0..12usize,
        prop::sample::select(SHARDS),
    );
    let mutations = prop::collection::vec(mutation, 0..5);
    (0..texts.len(), mutations).prop_map(move |(index, mutations)| {
        mutations
            .iter()
            .fold(texts[index].clone(), |text, (at, length, shard)| {
                let chars: Vec<char> = text.chars().collect();
                let at = at.index(chars.len() + 1);
                let end = (at + length).min(chars.len());
                chars[..at].iter().collect::<String>()
                    + shard
                    + &chars[end..].iter().collect::<String>()
            })
    })
}

/// Un fichier abîmé est refusé ou lu, sans panique ; lu, il se modifie ou reste intact.
#[test]
fn survives_mutilated_files() {
    let (valid, refused) = (Cell::new(0), Cell::new(0));
    run(
        "fichiers-abimes",
        &(mutilated_file(), any::<u16>()),
        |(text, pick), record| {
            let Ok(value) = parse(&text) else {
                return Ok(());
            };
            valid.set(valid.get() + 1);
            record(&text, &value, None);
            let (wanted, _) = change(&value, &[pick]);
            match patch(&text, &wanted) {
                Ok(edited) => {
                    record(&edited, &wanted, Some(&text));
                    check(normal(&parse(&edited).unwrap()) == normal(&wanted), || {
                        edited
                    })
                }
                Err(e) => {
                    refused.set(refused.get() + 1);
                    check(e.code == Code::YamlNotReproduced, || format!("{e}\n{text}"))
                }
            }
        },
    );
    assert!(valid.get() > 0, "aucun fichier lisible");
    println!(
        "fichiers-abimes : {} lisibles, {} modifications refusées",
        valid.get(),
        refused.get()
    );
}

#[test]
fn never_panics_on_noise() {
    let noise = prop_oneof![
        prop::collection::vec(prop::sample::select(SHARDS), 0..40).prop_map(|s| s.concat()),
        prop::collection::vec(any::<char>(), 0..60).prop_map(String::from_iter),
        prop::collection::vec(any::<u8>(), 0..80)
            .prop_map(|b| String::from_utf8_lossy(&b).into_owned()),
    ];
    run(
        "bruit",
        &(noise, values::value()),
        |(text, wanted), record| {
            if let Ok(value) = parse(&text) {
                record(&text, &value, None);
            }
            if let Ok(edited) = patch(&text, &wanted) {
                record(&edited, &wanted, Some(&text));
                check(normal(&parse(&edited).unwrap()) == normal(&wanted), || {
                    edited
                })?;
            }
            Ok(())
        },
    );
}
