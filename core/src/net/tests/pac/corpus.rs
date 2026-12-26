//! Réponses attendues de chaque script de `fixtures/pac`, ici et sous Windows.

use super::*;
use crate::net::proxy::from_script;
use std::path::{Path, PathBuf};

/// Un script et les réponses qu'annoncent ses premières lignes : `//= adresse -> réponse`. `~` à la place de `=` : Windows n'a pas à dire de même.
struct Case {
    file: PathBuf,
    sign: char,
    url: String,
    expected: String,
}

fn cases() -> Vec<Case> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/pac");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    files.sort();
    assert!(files.len() >= 15);
    let read = |file: PathBuf| {
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
        let lines: Vec<_> = text
            .lines()
            .filter_map(|line| line.strip_prefix("//"))
            .map(str::to_owned)
            .collect();
        lines.into_iter().filter_map(move |line| {
            let sign = line.chars().next().filter(|sign| "=~!".contains(*sign))?;
            let (url, expected) = line[1..].split_once(" -> ")?;
            Some(Case {
                file: file.clone(),
                sign,
                url: url.trim().to_owned(),
                expected: expected.to_owned(),
            })
        })
    };
    files.into_iter().flat_map(read).collect()
}

#[tokio::test]
async fn every_script_of_the_corpus_gives_its_answers() {
    let bench = Bench::new();
    let cases = cases();
    assert!(cases.len() > 60);
    for Case {
        file,
        sign,
        url,
        expected,
    } in cases
    {
        let choice = chosen(&bench.client, file.to_str().unwrap(), &url).await;
        let expected = match sign {
            '!' => expected,
            _ => listed(from_script(&expected).unwrap()),
        };
        assert_eq!(ways(choice), expected, "{} {url}", file.display());
    }
}

/// Ce que Windows écrirait : ni `DIRECT` après un proxy, ni port habituel. Une réponse illisible vaut chez lui une connexion directe, et un
/// script fautif une erreur, comme ici mais sans le dire.
#[cfg(windows)]
fn in_windows(expected: &str) -> String {
    match expected {
        "net.proxy_script_answer" => String::new(),
        "net.proxy_script_failed" => "erreur 12166".to_owned(),
        _ => {
            let proxies = expected.split("; ").filter(|one| *one != "DIRECT");
            let proxies =
                proxies.map(|one| one.trim_start_matches("PROXY ").trim_end_matches(":80"));
            proxies.collect::<Vec<_>>().join(";")
        }
    }
}

/// L'autre implantation : Windows joue les mêmes scripts, servis par ce poste.
#[cfg(windows)]
#[tokio::test]
async fn windows_gives_the_same_answers() {
    let mut differences = Vec::new();
    let compared = cases().into_iter().filter(|case| case.sign != '~');
    let compared: Vec<_> = compared.collect();
    for Case {
        file,
        url,
        expected,
        ..
    } in &compared
    {
        let script = std::fs::read(file).unwrap();
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig\r\nContent-Length: {}\r\n\r\n",
            script.len()
        );
        let (port, _asked) = replying([head.as_bytes(), &script].concat()).await;
        // Windows garde les scripts par adresse.
        let name = file.file_name().unwrap().to_string_lossy();
        let address = format!("http://127.0.0.1:{port}/{name}");
        let asked = url.clone();
        let answer = move || crate::net::winhttp::answer(&address, &asked);
        let answer = match tokio::task::spawn_blocking(answer).await.unwrap() {
            Ok(answer) => answer,
            Err(error) => format!("erreur {}", error.raw_os_error().unwrap()),
        };
        if answer != in_windows(expected) {
            differences.push(format!("{name} {url} : {expected} | {answer}"));
        }
    }
    assert!(compared.len() > 40, "{}", compared.len());
    assert_eq!(differences, Vec::<String>::new());
}

/// La recherche du script annoncé par le réseau interroge le même service, par une autre fonction, qui répond depuis un fil à elle. Ici, le
/// script est donné : aucun réseau n'est interrogé.
#[cfg(windows)]
#[tokio::test]
async fn windows_tells_how_a_script_ended() {
    use windows_sys::Win32::Networking::WinHttp::ERROR_WINHTTP_SCRIPT_EXECUTION_ERROR;
    // Windows ne connaît pas les noms de nos essais.
    let here = |address: String| address.replace("pac.test", "127.0.0.1");
    let silent = serve(|stream| async move {
        let _kept = stream;
        std::future::pending().await
    });
    let silent = format!("http://127.0.0.1:{}/", silent.await);
    let (sound, _one) = serving(&always("DIRECT")).await;
    let (faulty, _two) = serving("function (").await;
    let (last, _three) = serving(&always("DIRECT")).await;
    for (address, seconds, expected) in [
        (here(sound), 60, Some(0)),
        (here(faulty), 60, Some(ERROR_WINHTTP_SCRIPT_EXECUTION_ERROR)),
        // Abandonnée : Windows y répond quand même, à personne. La question suivante n'en souffre pas.
        (silent, 1, None),
        (here(last), 60, Some(0)),
    ] {
        let patience = Duration::from_secs(seconds);
        let asked = move || crate::net::winhttp::outcome_of(&address, patience);
        let told = tokio::task::spawn_blocking(asked).await.unwrap();
        assert_eq!(told, expected);
    }
}
