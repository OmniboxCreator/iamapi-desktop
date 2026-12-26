//! Heure locale. L'une des deux saisons au moins montre que notre correctif de QuickJS est en place : sans lui, Windows donne à toutes les
//! dates le décalage d'aujourd'hui.

use super::*;

/// Décalage en minutes à cet instant, d'après le système lui-même.
fn offset(seconds: i64) -> i64 {
    let (program, args) = if cfg!(windows) {
        let instant = format!("[DateTimeOffset]::FromUnixTimeSeconds({seconds})");
        let query = format!("[TimeZoneInfo]::Local.GetUtcOffset({instant}).TotalMinutes");
        (
            "powershell",
            vec!["-NoProfile".to_owned(), "-Command".to_owned(), query],
        )
    } else {
        ("date", vec![format!("--date=@{seconds}"), "+%z".to_owned()])
    };
    // L'enfant n'hérite pas de cette variable.
    let output = Command::new(program)
        .args(args)
        .env_remove("TZ")
        .output()
        .unwrap();
    let written = String::from_utf8(output.stdout)
        .unwrap()
        .trim()
        .parse::<i64>()
        .unwrap();
    // `+0130` : une heure et demie.
    if cfg!(windows) {
        written
    } else {
        written / 100 * 60 + written % 100
    }
}

#[tokio::test]
async fn dates_of_both_seasons_have_their_own_offset() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    let instants = [1_704_110_400, 1_719_835_200, 0, 4_102_444_800];
    let code = format!(
        "for (const s of {instants:?}) {{ const d = new Date(s * 1000);
           console.log(-d.getTimezoneOffset(), new Date(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours()).getTime() === s * 1000); }}"
    );
    let outcome = runner.run(&job(&code), &Echo).await.unwrap();
    let expected = instants.map(|one| format!("{} true", offset(one)));
    assert_eq!(journal(&outcome), expected.join("\n"));
}
