//! `pm.vault`, importé puis joué : un script range au coffre de ce poste le jeton qu'il vient d'obtenir, et les envois suivants s'en servent.

use super::network::{API, CLIENT, OPENAM, TOKEN, openam, run, told};
use super::*;
use crate::token::requests;

const TOKEN_NAME: &str = "vault_token";

fn named(code: Code) -> String {
    text(code, [("name", TOKEN_NAME)])
}

#[test]
fn a_token_kept_by_a_postman_script_serves_the_next_sends() {
    let (port, received) = serve(openam);
    let bench = Bench::imported("vault.json");
    bench.secret("collection", "vault_client_secret", CLIENT);
    let servers = ["--allow-host", OPENAM, "--allow-host", API];
    let base = [&["Comptes.yml", "--scripts"][..], &servers].concat();

    // Le jeton arrive, mais rien ne permet de le ranger : tout s'arrête, et la commande dit quoi écrire.
    let shown = run(&bench, port, &base);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    for told in [Code::ScriptSecretRefused, Code::CliSecretWrite].map(named) {
        assert!(shown.errors.contains(&told), "{told} : {}", shown.errors);
    }
    let sent = requests(&received);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].ends_with(&format!("client_secret={CLIENT}")));

    let writes = ["--allow-secret-write", TOKEN_NAME];
    let shown = run(&bench, port, &[&base[..], &writes].concat());
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(shown.output, br#"{"compte":"ada"}"#);
    assert!(shown.errors.contains("nouveau jeton"), "{}", shown.errors);
    assert!(!shown.errors.contains(TOKEN), "{}", shown.errors);
    assert_eq!(requests(&received).len(), 2);

    // Il sert encore, sans que le script ait rien à écrire. Personne ne l'a accepté pour ce serveur dans l'application.
    let shown = run(&bench, port, &base);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(!shown.errors.contains("nouveau jeton"), "{}", shown.errors);
    assert_eq!(requests(&received).len(), 1);
    let shown = run(&bench, port, &["Comptes.yml", "--scripts"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    let refusal = text(Code::CliServer, [("name", TOKEN_NAME), ("server", API)]);
    assert!(shown.errors.contains(&refusal), "{}", shown.errors);
    assert!(shown.errors.contains(&told(Code::CliHost, API)));
    assert!(requests(&received).is_empty());

    // Effacé par un script, il est redemandé.
    let forget = [&["Oublier.yml", "--scripts"][..], &servers, &writes].concat();
    let shown = run(&bench, port, &forget);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(requests(&received).len(), 1);
    let shown = run(&bench, port, &[&base[..], &writes].concat());
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(shown.errors.contains("nouveau jeton"), "{}", shown.errors);
}
