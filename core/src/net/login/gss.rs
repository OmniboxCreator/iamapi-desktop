//! Kerberos sous Linux, par la bibliothèque du système (MIT), ouverte au premier usage : l'application démarre sans elle. Elle lit
//! `krb5.conf` et le ticket de `kinit`, où qu'il soit rangé. Déclarations reprises de `gssapi/gssapi.h`.

#![allow(
    unsafe_code,
    reason = "appels à GSSAPI, seul accès au ticket de l'utilisateur ; chaque bloc dit pourquoi il est juste"
)]

use super::{Mechanism, Opening};
use crate::error::{Code, Error, Result};
use crate::vault::Secret;
use libloading::Library;
use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;

/// Nom stable depuis 2004.
///
/// shortcut: Heimdal (`libgssapi.so.3`) n'est pas essayé, à lever si une distribution de l'équipe n'a que lui.
const LIBRARY: &str = "libgssapi_krb5.so.2";

type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Buffer {
    length: usize,
    value: *const c_void,
}

impl Buffer {
    const EMPTY: Self = Self {
        length: 0,
        value: ptr::null(),
    };

    fn of(bytes: &[u8]) -> Self {
        Self {
            length: bytes.len(),
            value: bytes.as_ptr().cast(),
        }
    }
}

#[repr(C)]
struct Oid {
    length: u32,
    elements: *const u8,
}

impl Oid {
    const fn of<const N: usize>(der: &'static [u8; N]) -> Self {
        Self {
            length: N as u32,
            elements: der.as_ptr(),
        }
    }
}

// SAFETY: ne pointe que vers des octets constants, que personne ne modifie.
unsafe impl Sync for Oid {}

#[repr(C)]
struct OidSet {
    count: usize,
    elements: *const Oid,
}

#[repr(C)]
struct ChannelBindings {
    initiator_type: u32,
    initiator: Buffer,
    acceptor_type: u32,
    acceptor: Buffer,
    application: Buffer,
}

static SPNEGO: Oid = Oid::of(b"\x2b\x06\x01\x05\x05\x02");
static KRB5: Oid = Oid::of(b"\x2a\x86\x48\x86\xf7\x12\x01\x02\x02");
static HOST_SERVICE: Oid = Oid::of(b"\x2a\x86\x48\x86\xf7\x12\x01\x02\x01\x04");
static USER_NAME: Oid = Oid::of(b"\x2a\x86\x48\x86\xf7\x12\x01\x02\x01\x01");

const INITIATE: i32 = 1;
/// Authentification mutuelle. HTTP ne vérifie pas la preuve que rend le serveur, mais un serveur MIT ne dit pourquoi il refuse un ticket
/// qu'à celui qui l'a demandée.
const MUTUAL: u32 = 2;

type ImportName = unsafe extern "C" fn(*mut u32, *const Buffer, *const Oid, *mut Handle) -> u32;
type AcquireWithPassword = unsafe extern "C" fn(
    *mut u32,
    Handle,
    *const Buffer,
    u32,
    *const OidSet,
    i32,
    *mut Handle,
    *mut *mut OidSet,
    *mut u32,
) -> u32;
type InitContext = unsafe extern "C" fn(
    *mut u32,
    Handle,
    *mut Handle,
    Handle,
    *const Oid,
    u32,
    u32,
    *const ChannelBindings,
    *const Buffer,
    *mut *const Oid,
    *mut Buffer,
    *mut u32,
    *mut u32,
) -> u32;
type DisplayStatus =
    unsafe extern "C" fn(*mut u32, u32, i32, *const Oid, *mut u32, *mut Buffer) -> u32;
type ReleaseBuffer = unsafe extern "C" fn(*mut u32, *mut Buffer) -> u32;
type Release = unsafe extern "C" fn(*mut u32, *mut Handle) -> u32;
type DeleteContext = unsafe extern "C" fn(*mut u32, *mut Handle, *mut Buffer) -> u32;

struct Api {
    import_name: ImportName,
    acquire_with_password: AcquireWithPassword,
    init_context: InitContext,
    display_status: DisplayStatus,
    release_buffer: ReleaseBuffer,
    release_name: Release,
    release_credential: Release,
    delete_context: DeleteContext,
    /// Jamais déchargée : les fonctions ci-dessus vivent autant qu'elle.
    _library: Library,
}

fn api() -> Result<&'static Api> {
    static API: OnceLock<std::result::Result<Api, String>> = OnceLock::new();
    let api = API.get_or_init(|| load(LIBRARY).map_err(|error| error.to_string()));
    let absent = |cause: &String| Error::new(Code::LoginLibrary, []).caused_by(cause.clone());
    api.as_ref().map_err(absent)
}

fn load(name: &str) -> std::result::Result<Api, libloading::Error> {
    // SAFETY: bibliothèque du système, dont le chargement n'a pas d'effet ; signatures conformes à son en-tête public.
    unsafe {
        let library = Library::new(name)?;
        Ok(Api {
            import_name: *library.get(b"gss_import_name")?,
            acquire_with_password: *library.get(b"gss_acquire_cred_with_password")?,
            init_context: *library.get(b"gss_init_sec_context")?,
            display_status: *library.get(b"gss_display_status")?,
            release_buffer: *library.get(b"gss_release_buffer")?,
            release_name: *library.get(b"gss_release_name")?,
            release_credential: *library.get(b"gss_release_cred")?,
            delete_context: *library.get(b"gss_delete_sec_context")?,
            _library: library,
        })
    }
}

/// Numéro de Kerberos (`krb5.h`, table `krb5`), que GSSAPI rend tel quel.
const fn kerberos(offset: i32) -> u32 {
    (-1_765_328_384 + offset) as u32
}

/// Cause d'un refus, d'après ses numéros : le texte de la bibliothèque dépend de sa version et de la langue.
fn cause(major: u32, minor: u32) -> Option<Code> {
    const NO_CREDENTIAL: u32 = 7;
    const CREDENTIAL_EXPIRED: u32 = 11;
    /// Numéros de Kerberos, par cause.
    const KNOWN: [(&[i32], Code); 7] = [
        // Compte inconnu, mot de passe refusé, réponse indéchiffrable.
        (&[6, 24, 31, 210], Code::LoginAccount),
        // Compte révoqué, mot de passe périmé.
        (&[1, 18, 23], Code::LoginAccountClosed),
        (&[7], Code::LoginServerUnknown),
        (&[32], Code::LoginTicketExpired),
        (&[33, 37, 147], Code::LoginClock),
        (&[141, 195], Code::LoginTicketMissing),
        // Royaume sans contrôleur connu, joignable, ou dont le nom se résolve.
        (&[154, 156, 220], Code::LoginDomain),
    ];
    let mut known = KNOWN.iter();
    let found = known.find(|(offsets, _)| offsets.iter().any(|&one| kerberos(one) == minor));
    if let Some((_, code)) = found {
        return Some(*code);
    }
    match major >> 16 {
        NO_CREDENTIAL => Some(Code::LoginTicketMissing),
        CREDENTIAL_EXPIRED => Some(Code::LoginTicketExpired),
        _ => None,
    }
}

impl Api {
    /// Les 16 bits de poids fort portent les erreurs, les autres de simples indications.
    fn check(&self, major: u32, minor: u32, host: &str) -> Result<()> {
        if major >> 16 == 0 {
            return Ok(());
        }
        let error = match cause(major, minor) {
            Some(Code::LoginServerUnknown) => {
                Error::new(Code::LoginServerUnknown, [("host", host.to_owned())])
            }
            Some(code) => Error::new(code, []),
            None => {
                let code = if minor == 0 { major } else { minor };
                Error::new(Code::LoginFailed, [("code", format!("{code:#010x}"))])
            }
        };
        Err(error.caused_by(format!("{} ; {}", self.text(major, 1), self.text(minor, 2))))
    }

    fn text(&self, code: u32, kind: i32) -> String {
        let (mut minor, mut next, mut text) = (0, 0, Buffer::EMPTY);
        // SAFETY: pointeurs valides le temps de l'appel ; le tampon rendu est repris par `take`.
        unsafe { (self.display_status)(&mut minor, code, kind, &KRB5, &mut next, &mut text) };
        String::from_utf8_lossy(&self.take(text)).into_owned()
    }

    fn take(&self, mut buffer: Buffer) -> Vec<u8> {
        if buffer.value.is_null() {
            return Vec::new();
        }
        // SAFETY: la bibliothèque garantit `length` octets lisibles jusqu'à `gss_release_buffer`, appelé une seule fois.
        unsafe {
            let bytes = std::slice::from_raw_parts(buffer.value.cast(), buffer.length).to_vec();
            (self.release_buffer)(&mut 0, &mut buffer);
            bytes
        }
    }

    fn forget(&self, context: &mut Handle) {
        // SAFETY: contexte nul, que la bibliothèque ignore, ou valide ; elle remet la poignée à zéro.
        unsafe { (self.delete_context)(&mut 0, context, ptr::null_mut()) };
    }

    fn import(&self, name: &str, kind: &Oid) -> Result<Handle> {
        let (mut minor, mut handle) = (0, ptr::null_mut());
        let written = Buffer::of(name.as_bytes());
        // SAFETY: le nom vit pendant l'appel, qui le copie.
        let major = unsafe { (self.import_name)(&mut minor, &written, kind, &mut handle) };
        self.check(major, minor, "").map(|()| handle)
    }
}

/// SPNEGO, que HTTP demande, cache la cause d'un refus : son numéro à lui n'en dit rien. Kerberos seul la nomme. Un compte saisi lui
/// est donc présenté d'abord, et un refus de SPNEGO lui est soumis.
pub struct Context {
    api: &'static Api,
    host: String,
    target: Handle,
    /// Compte saisi, pour Kerberos puis pour SPNEGO. Nuls : ticket du cache, que `gss_init_sec_context` prend par défaut.
    kerberos: Handle,
    credential: Handle,
    context: Handle,
    binding: Option<Vec<u8>>,
}

// SAFETY: un contexte GSSAPI peut changer de fil tant qu'un seul s'en sert à la fois, ce que `&mut self` impose.
unsafe impl Send for Context {}

impl Context {
    pub fn new(opening: Opening) -> Result<Self> {
        let api = api()?;
        let mut context = Self {
            api,
            target: api.import(&format!("HTTP@{}", opening.host), &HOST_SERVICE)?,
            host: opening.shown,
            kerberos: ptr::null_mut(),
            credential: ptr::null_mut(),
            context: ptr::null_mut(),
            binding: opening.binding,
        };
        if let Some(account) = &opening.account {
            // Un mot de passe faux s'arrête à la première ligne : un seul essai, le compte ne se verrouille pas deux fois plus vite.
            context.kerberos = context.log_in(account, &KRB5)?;
            context.credential = context.log_in(account, &SPNEGO)?;
        }
        Ok(context)
    }

    /// Ticket obtenu en mémoire : le cache de l'utilisateur n'est ni lu, ni modifié.
    ///
    /// La preuve du mot de passe part au contrôleur du royaume que nomme le compte, donc choisi par la collection, avant toute requête :
    /// ce royaume est l'un des serveurs de [`crate::request::Resolved::recipients`], que l'appelant fait accepter.
    fn log_in(&self, (user, password): &(String, Secret), mechanism: &Oid) -> Result<Handle> {
        // MIT ne connaît que `nom@ROYAUME`.
        let user = match user.split_once('\\') {
            Some((realm, name)) => format!("{name}@{}", realm.to_uppercase()),
            None => user.clone(),
        };
        let mut name = self.api.import(&user, &USER_NAME)?;
        let mechanisms = OidSet {
            count: 1,
            elements: mechanism,
        };
        let (mut minor, mut credential) = (0, ptr::null_mut());
        // SAFETY: pointeurs valides pendant l'appel ; `name` est libéré ensuite, `credential` par `drop`.
        let major = unsafe {
            let major = (self.api.acquire_with_password)(
                &mut minor,
                name,
                &Buffer::of(password.expose().as_bytes()),
                0,
                &mechanisms,
                INITIATE,
                &mut credential,
                ptr::null_mut(),
                ptr::null_mut(),
            );
            (self.api.release_name)(&mut 0, &mut name);
            major
        };
        let checked = self.api.check(major, minor, &self.host);
        checked.map(|()| credential)
    }

    /// Prépare un message pour ce contexte, créé s'il est nul.
    fn initiate(
        &self,
        (mechanism, credential): (&Oid, Handle),
        context: &mut Handle,
        challenge: &[u8],
    ) -> Result<Vec<u8>> {
        let bindings = self.binding.as_deref().map(|data| ChannelBindings {
            initiator_type: 0,
            initiator: Buffer::EMPTY,
            acceptor_type: 0,
            acceptor: Buffer::EMPTY,
            application: Buffer::of(data),
        });
        let input = Buffer::of(challenge);
        let (mut minor, mut output) = (0, Buffer::EMPTY);
        // SAFETY: chaque pointeur désigne une variable locale ou un champ, vivants pendant l'appel ; `output` est repris ensuite.
        // Pas de délégation du ticket : le serveur pourrait s'en servir ailleurs.
        let major = unsafe {
            (self.api.init_context)(
                &mut minor,
                credential,
                context,
                self.target,
                mechanism,
                MUTUAL,
                0,
                bindings.as_ref().map_or(ptr::null(), ptr::from_ref),
                &input,
                ptr::null_mut(),
                &mut output,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        let token = self.api.take(output);
        let checked = self.api.check(major, minor, &self.host);
        checked.map(|()| token)
    }

    /// Cause que donne Kerberos, si c'est lui qui refuse.
    fn explain(&self, error: Error) -> Error {
        let mut context = ptr::null_mut();
        let told = self.initiate((&KRB5, self.kerberos), &mut context, &[]);
        self.api.forget(&mut context);
        told.err().unwrap_or(error)
    }
}

impl Mechanism for Context {
    fn step(&mut self, challenge: Option<&[u8]>) -> Result<Vec<u8>> {
        let mut context = self.context;
        let input = challenge.unwrap_or_default();
        let done = self.initiate((&SPNEGO, self.credential), &mut context, input);
        self.context = context;
        match challenge {
            None => done.map_err(|error| self.explain(error)),
            Some(_) => done,
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        self.api.forget(&mut self.context);
        // SAFETY: poignées nulles, que la bibliothèque ignore, ou valides ; chacune n'est libérée qu'ici.
        unsafe {
            for credential in [&mut self.credential, &mut self.kerberos] {
                (self.api.release_credential)(&mut 0, credential);
            }
            (self.api.release_name)(&mut 0, &mut self.target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une bibliothèque absente est une erreur à dire, pas un arrêt.
    #[test]
    fn a_missing_library_is_an_error() {
        assert!(load("libgssapi-absente.so.2").is_err());
    }

    #[test]
    fn a_refusal_is_named_after_its_numbers() {
        for (major, minor, expected) in [
            (0xd0000, kerberos(24), Some(Code::LoginAccount)),
            (0xd0000, kerberos(37), Some(Code::LoginClock)),
            (0xd0000, kerberos(33), Some(Code::LoginClock)),
            (0x70000, 100_001, Some(Code::LoginTicketMissing)),
            (0xb0000, 0, Some(Code::LoginTicketExpired)),
            (0xd0000, 12, None),
        ] {
            assert_eq!(cause(major, minor), expected, "{major:#x} {minor}");
        }
    }
}
