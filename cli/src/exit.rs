//! Codes de sortie, les mêmes pour une requête, une série et un script. De plusieurs raisons d'échouer, le plus grand l'emporte.

use crate::consent::is_refusal;
use iamapi_core::error::Code;

pub const PASSED: u8 = 0;
/// Une requête, un test ou un script a échoué, ou rien n'a joué.
pub const FAILED: u8 = 1;
/// La ligne de commande ne convient pas.
pub const MISUSED: u8 = 2;
/// Fichier ou collection illisible.
pub const UNREADABLE: u8 = 3;
pub const NO_ENVIRONMENT: u8 = 4;
pub const BAD_DATA: u8 = 5;
/// Un accord ou un secret manque.
pub const REFUSED: u8 = 6;
/// Par un signal, ou Entrée à une question : ce que rend un interpréteur de commandes après Ctrl+C.
pub const STOPPED: u8 = 130;

pub fn of(code: Code) -> u8 {
    match code {
        Code::ScriptSkipped => return PASSED,
        Code::CliCancelled => return STOPPED,
        // Le fichier de `--output` ou d'un rapport, refusé avant l'envoi ; un coffre que rien ne désigne.
        Code::StoreWrite | Code::CliExternalUnknown | Code::CliCollections => return MISUSED,
        Code::CliLink | Code::CliNoCollection | Code::SeriesAbsent | Code::VarsDotenv => {
            return UNREADABLE;
        }
        code if lacks_agreement(code) => return REFUSED,
        _ => {}
    }
    let key = code.as_str();
    let starts = |known: &[&str]| known.iter().any(|one| key.starts_with(one));
    if starts(&["run.environment"]) {
        NO_ENVIRONMENT
    } else if starts(&["series.data_"]) {
        BAD_DATA
    } else if starts(&["cli.option"]) {
        MISUSED
    } else if starts(&["yaml.", "store.", "run.", "model."]) {
        UNREADABLE
    } else {
        FAILED
    }
}

/// Un accord ou un secret qui n'est pas là : rien n'est parti sans lui.
fn lacks_agreement(code: Code) -> bool {
    let is_sign_in = matches!(
        code,
        Code::OauthTokenNeeded | Code::CliNoBrowser | Code::CliBrowserFailed
    );
    let is_key = code == Code::VarsDotenvKeys;
    is_refusal(code) || is_sign_in || is_key || code.as_str().starts_with("secrets.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_of_error_has_its_own_code() {
        for (code, expected) in [
            (Code::ScriptSkipped, PASSED),
            (Code::NetClosed, FAILED),
            (Code::RequestMissingVariables, FAILED),
            (Code::CliOptionSeries, MISUSED),
            (Code::StoreWrite, MISUSED),
            (Code::CliCollections, MISUSED),
            (Code::StoreMissing, UNREADABLE),
            (Code::YamlSyntax, UNREADABLE),
            (Code::RunFile, UNREADABLE),
            (Code::SeriesAbsent, UNREADABLE),
            (Code::RunEnvironment, NO_ENVIRONMENT),
            (Code::RunEnvironmentParent, NO_ENVIRONMENT),
            (Code::SeriesDataQuote, BAD_DATA),
            (Code::CliServer, REFUSED),
            (Code::VarsDotenv, UNREADABLE),
            (Code::VarsDotenvKeys, REFUSED),
            (Code::CliOptionSameFile, MISUSED),
            (Code::SecretsPassphraseWrong, REFUSED),
            (Code::CliNoBrowser, REFUSED),
            (Code::CliCancelled, STOPPED),
        ] {
            assert_eq!(of(code), expected, "{}", code.as_str());
        }
    }
}
