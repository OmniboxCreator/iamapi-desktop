//! Ce que Windows emploie comme proxy pour cet utilisateur : réglages, stratégies du poste comprises, et script annoncé par le réseau (WPAD).

#![allow(
    unsafe_code,
    reason = "WinHTTP, seul à connaître ces réglages quand une stratégie les impose ; chaque bloc dit pourquoi il est juste"
)]

use super::pac::DETECTION;
use super::proxy::WindowsSettings;
use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut, with_exposed_provenance_mut};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_IO_PENDING, GlobalFree};
use windows_sys::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_AUTODETECTION_FAILED, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_ASYNC_RESULT,
    WINHTTP_AUTO_DETECT_TYPE_DHCP, WINHTTP_AUTO_DETECT_TYPE_DNS_A, WINHTTP_AUTOPROXY_AUTO_DETECT,
    WINHTTP_AUTOPROXY_OPTIONS, WINHTTP_CALLBACK_FLAG_GETPROXYFORURL_COMPLETE,
    WINHTTP_CALLBACK_FLAG_REQUEST_ERROR, WINHTTP_CALLBACK_STATUS_REQUEST_ERROR,
    WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WINHTTP_FLAG_ASYNC, WinHttpCloseHandle,
    WinHttpCreateProxyResolver, WinHttpDetectAutoProxyConfigUrl,
    WinHttpGetIEProxyConfigForCurrentUser, WinHttpGetProxyForUrlEx, WinHttpOpen,
    WinHttpSetStatusCallback,
};
use windows_sys::core::PWSTR;

const EVERYWHERE: u32 = WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;

/// Réglages de la connexion en cours. Une milliseconde : ils se relisent à chaque envoi.
pub(super) fn settings() -> io::Result<WindowsSettings> {
    let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    // SAFETY: structure à nous, que Windows remplit.
    if unsafe { WinHttpGetIEProxyConfigForCurrentUser(&raw mut config) } == 0 {
        let error = io::Error::last_os_error();
        // Un compte qui n'a jamais eu de réglages Internet n'a pas de proxy.
        return match error.kind() {
            io::ErrorKind::NotFound => Ok(WindowsSettings::default()),
            _ => Err(error),
        };
    }
    Ok(WindowsSettings {
        detects: config.fAutoDetect != 0,
        script: taken(config.lpszAutoConfigUrl),
        server: taken(config.lpszProxy),
        bypass: taken(config.lpszProxyBypass),
    })
}

/// Adresse du script que le réseau annonce, par DHCP puis par DNS. Bloquant, parfois plusieurs secondes.
pub(super) fn detect() -> Option<String> {
    // La question directe coûte 1,3 s à chaque processus quand personne n'annonce rien, ce qui est le cas ordinaire (mesuré, Windows 10).
    // Un service de Windows, lui, le sait déjà pour tout le poste.
    if is_known_absent() {
        return None;
    }
    let mut url: PWSTR = null_mut();
    // SAFETY: Windows y écrit une adresse qui est ensuite à nous, ou n'y touche pas.
    let is_found = unsafe { WinHttpDetectAutoProxyConfigUrl(EVERYWHERE, &raw mut url) } != 0;
    Some(taken(url)).filter(|url| is_found && !url.is_empty())
}

fn is_known_absent() -> bool {
    let options = WINHTTP_AUTOPROXY_OPTIONS {
        dwFlags: WINHTTP_AUTOPROXY_AUTO_DETECT,
        dwAutoDetectFlags: EVERYWHERE,
        ..Default::default()
    };
    outcome(&options, DETECTION) == Some(ERROR_WINHTTP_AUTODETECTION_FAILED)
}

/// Ce que ce service dit d'un script : zéro s'il a répondu, sinon l'erreur de Windows. `None` : pas de réponse à temps.
///
/// D'après la documentation de Microsoft, `WinHttpGetProxyForUrlEx` ne joue jamais le script dans ce processus. `WinHttpGetProxyForUrl`, plus
/// simple, peut le faire si le service est en panne : le drapeau qui l'interdit n'est promis que pour Windows Server 2003.
fn outcome(options: &WINHTTP_AUTOPROXY_OPTIONS, patience: Duration) -> Option<u32> {
    const WANTED: u32 =
        WINHTTP_CALLBACK_FLAG_REQUEST_ERROR | WINHTTP_CALLBACK_FLAG_GETPROXYFORURL_COMPLETE;
    // Adresse neutre : un script trouvé la reçoit.
    let url = wide("http://wpad/");
    let (sender, told) = channel();
    let mut resolver = null_mut();
    // SAFETY: chaînes terminées par zéro et structures à nous, vivantes pendant les appels. Chaque poignée n'est fermée qu'une fois, le
    // résolveur avant sa session. `asked` appartient à `answered` dès que Windows accepte la question, sinon il est repris ici.
    unsafe {
        let session = WinHttpOpen(
            null(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            WINHTTP_FLAG_ASYNC,
        );
        if session.is_null() {
            return None;
        }
        WinHttpSetStatusCallback(session, Some(answered), WANTED, 0);
        let mut outcome = None;
        if WinHttpCreateProxyResolver(session, &raw mut resolver) == 0 {
            let asked = Box::into_raw(Box::new(sender));
            let context = asked.expose_provenance();
            let started = WinHttpGetProxyForUrlEx(resolver, url.as_ptr(), options, context);
            match started {
                ERROR_IO_PENDING => outcome = told.recv_timeout(patience).ok(),
                _ => drop(Box::from_raw(asked)),
            }
            // Une question encore en cours s'arrête ici : Windows appelle alors `answered`, que plus personne n'écoute.
            WinHttpCloseHandle(resolver);
        }
        WinHttpCloseHandle(session);
        outcome
    }
}

/// Windows y répond à [`outcome`], une fois par question, depuis un fil à lui.
unsafe extern "system" fn answered(
    _: *mut c_void,
    asked: usize,
    status: u32,
    result: *mut c_void,
    _: u32,
) {
    let error = match status {
        // SAFETY: avec ce statut, Windows donne une telle structure, vivante pendant cet appel.
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => unsafe {
            (*result.cast::<WINHTTP_ASYNC_RESULT>()).dwError
        },
        _ => 0,
    };
    // SAFETY: vient de `Box::into_raw` dans `outcome`, qui nous l'a laissé. Seules les deux réponses finales sont demandées, et Windows n'en
    // donne qu'une par question : il n'est repris qu'ici.
    let sender = unsafe { Box::from_raw(with_exposed_provenance_mut::<Sender<u32>>(asked)) };
    let _ = sender.send(error);
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Copie un texte que Windows nous donne, puis le lui rend. Vide s'il n'y en a pas.
fn taken(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: WinHTTP rend des chaînes terminées par zéro, allouées pour nous, que sa documentation demande de libérer par `GlobalFree`.
    // Chacune ne passe ici qu'une fois.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        let copy = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        GlobalFree(text.cast());
        copy
    }
}

/// Le script servi à cette adresse, terminée par zéro.
#[cfg(test)]
fn given(script: &[u16]) -> WINHTTP_AUTOPROXY_OPTIONS {
    WINHTTP_AUTOPROXY_OPTIONS {
        dwFlags: windows_sys::Win32::Networking::WinHttp::WINHTTP_AUTOPROXY_CONFIG_URL,
        lpszAutoConfigUrl: script.as_ptr(),
        ..Default::default()
    }
}

/// [`outcome`] sans rien chercher sur le réseau.
#[cfg(test)]
pub(super) fn outcome_of(script: &str, patience: Duration) -> Option<u32> {
    let script = wide(script);
    outcome(&given(&script), patience)
}

/// Réponse de Windows au script servi à cette adresse, vide pour une connexion directe : l'autre implantation à laquelle les essais comparent
/// la nôtre.
#[cfg(test)]
pub(super) fn answer(script: &str, url: &str) -> io::Result<String> {
    use windows_sys::Win32::Networking::WinHttp::{WINHTTP_PROXY_INFO, WinHttpGetProxyForUrl};
    let (script, url) = (wide(script), wide(url));
    let mut options = given(&script);
    let mut info = WINHTTP_PROXY_INFO::default();
    // SAFETY: chaînes terminées par zéro et structures à nous, vivantes pendant les appels. La session n'est fermée qu'une fois.
    let done = unsafe {
        let session = WinHttpOpen(null(), WINHTTP_ACCESS_TYPE_NO_PROXY, null(), null(), 0);
        if session.is_null() {
            return Err(io::Error::last_os_error());
        }
        let done =
            WinHttpGetProxyForUrl(session, url.as_ptr(), &raw mut options, &raw mut info) != 0;
        let error = io::Error::last_os_error();
        WinHttpCloseHandle(session);
        done.then_some(()).ok_or(error)
    };
    taken(info.lpszProxyBypass);
    let proxy = taken(info.lpszProxy);
    done.map(|()| proxy)
}
