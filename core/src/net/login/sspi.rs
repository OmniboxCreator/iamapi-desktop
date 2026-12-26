//! SSPI de Windows : session ouverte ou compte saisi, NTLM et Negotiate. Seul accès aux identifiants de la session.

#![allow(
    unsafe_code,
    reason = "appels à SSPI, seul accès à la session ouverte ; chaque bloc dit pourquoi il est juste"
)]

use super::binding::sec_channel_bindings;
use super::{Mechanism, Opening};
use crate::error::{Code, Error, Result};
use crate::vault::Secret;
use std::io;
use std::ptr;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authentication::Identity::{
    AcquireCredentialsHandleW, DeleteSecurityContext, FreeContextBuffer, FreeCredentialsHandle,
    ISC_REQ_ALLOCATE_MEMORY, InitializeSecurityContextW, SECBUFFER_CHANNEL_BINDINGS,
    SECBUFFER_TOKEN, SECBUFFER_VERSION, SECPKG_CRED_OUTBOUND, SECURITY_NATIVE_DREP, SecBuffer,
    SecBufferDesc,
};
use windows_sys::Win32::Security::Credentials::SecHandle;
use windows_sys::Win32::System::Rpc::{SEC_WINNT_AUTH_IDENTITY_UNICODE, SEC_WINNT_AUTH_IDENTITY_W};
use windows_sys::core::HRESULT;
use zeroize::Zeroizing;

/// shortcut: le nom du service est l'hôte tel qu'écrit, sans suivre un alias du DNS (CNAME) comme le font les navigateurs. À lever
/// si un serveur de l'équipe n'a de ticket que sous son vrai nom ; d'ici là, Windows y emploie NTLM.
pub struct Context {
    credential: SecHandle,
    context: Option<SecHandle>,
    target: Vec<u16>,
    host: String,
    binding: Option<Vec<u8>>,
    is_session: bool,
}

/// Compte saisi, sous la forme que lit Windows. Le mot de passe est effacé avec elle.
struct Typed {
    user: Zeroizing<Vec<u16>>,
    domain: Zeroizing<Vec<u16>>,
    password: Zeroizing<Vec<u16>>,
}

fn wide(text: &str) -> Zeroizing<Vec<u16>> {
    // D'un coup : un tampon qui grandit laisserait des morceaux du mot de passe en mémoire.
    let mut wide = Vec::with_capacity(text.len() + 1);
    wide.extend(text.encode_utf16());
    wide.push(0);
    Zeroizing::new(wide)
}

impl Typed {
    /// `nom@domaine` se passe entier : c'est Windows qui l'interprète.
    fn new((user, password): &(String, Secret)) -> Self {
        let (domain, user) = user.split_once('\\').unwrap_or(("", user));
        Self {
            user: wide(user),
            domain: wide(domain),
            password: wide(password.expose()),
        }
    }

    fn raw(&self) -> SEC_WINNT_AUTH_IDENTITY_W {
        let length = |text: &[u16]| text.len() as u32 - 1;
        SEC_WINNT_AUTH_IDENTITY_W {
            User: self.user.as_ptr().cast_mut(),
            UserLength: length(&self.user),
            Domain: self.domain.as_ptr().cast_mut(),
            DomainLength: length(&self.domain),
            Password: self.password.as_ptr().cast_mut(),
            PasswordLength: length(&self.password),
            Flags: SEC_WINNT_AUTH_IDENTITY_UNICODE,
        }
    }
}

/// Cause d'un refus, d'après son numéro : le texte de Windows est dans la langue de l'utilisateur. Un compte verrouillé ou expiré
/// n'en a pas d'autre qu'un mot de passe faux.
fn cause(status: HRESULT, is_session: bool) -> Option<Code> {
    Some(match status {
        SEC_E_NO_CREDENTIALS | SEC_E_UNKNOWN_CREDENTIALS if is_session => Code::LoginSessionMissing,
        SEC_E_NO_CREDENTIALS | SEC_E_UNKNOWN_CREDENTIALS | SEC_E_LOGON_DENIED => Code::LoginAccount,
        SEC_E_TARGET_UNKNOWN | SEC_E_WRONG_PRINCIPAL => Code::LoginServerUnknown,
        SEC_E_NO_AUTHENTICATING_AUTHORITY => Code::LoginDomain,
        SEC_E_TIME_SKEW => Code::LoginClock,
        SEC_E_CONTEXT_EXPIRED => Code::LoginTicketExpired,
        SEC_E_INVALID_TOKEN | SEC_E_MESSAGE_ALTERED => Code::LoginChallenge,
        _ => return None,
    })
}

fn check(status: HRESULT, host: &str, is_session: bool) -> Result<HRESULT> {
    if status >= 0 {
        return Ok(status);
    }
    let error = match cause(status, is_session) {
        Some(Code::LoginServerUnknown) => {
            Error::new(Code::LoginServerUnknown, [("host", host.to_owned())])
        }
        Some(code) => Error::new(code, []),
        None => Error::new(Code::LoginFailed, [("code", format!("{status:#010x}"))]),
    };
    Err(error.caused_by(io::Error::from_raw_os_error(status)))
}

impl Context {
    pub fn new(opening: Opening) -> Result<Self> {
        let package = if opening.is_negotiate {
            "Negotiate"
        } else {
            "NTLM"
        };
        let package = wide(package);
        let typed = opening.account.as_ref().map(Typed::new);
        let raw = typed.as_ref().map(Typed::raw);
        let identity = raw.as_ref().map_or(ptr::null(), ptr::from_ref);
        let mut credential = SecHandle::default();
        // SAFETY: chaînes terminées par zéro et structure vivantes pendant l'appel, qui les copie. Identité nulle : Windows prend celle
        // de la session ouverte.
        let status = unsafe {
            AcquireCredentialsHandleW(
                ptr::null(),
                package.as_ptr(),
                SECPKG_CRED_OUTBOUND,
                ptr::null(),
                identity.cast(),
                None,
                ptr::null(),
                &mut credential,
                &mut 0,
            )
        };
        let is_session = typed.is_none();
        check(status, &opening.shown, is_session)?;
        Ok(Self {
            credential,
            context: None,
            target: wide(&format!("HTTP/{}", opening.host)).to_vec(),
            host: opening.shown,
            binding: opening.binding.as_deref().map(sec_channel_bindings),
            is_session,
        })
    }
}

fn buffer(kind: u32, bytes: &[u8]) -> SecBuffer {
    SecBuffer {
        cbBuffer: bytes.len() as u32,
        BufferType: kind,
        pvBuffer: bytes.as_ptr().cast_mut().cast(),
    }
}

fn described(buffers: &mut [SecBuffer]) -> SecBufferDesc {
    SecBufferDesc {
        ulVersion: SECBUFFER_VERSION,
        cBuffers: buffers.len() as u32,
        pBuffers: buffers.as_mut_ptr(),
    }
}

/// Reprend un tampon que Windows a alloué.
fn take(produced: SecBuffer) -> Vec<u8> {
    if produced.pvBuffer.is_null() {
        return Vec::new();
    }
    // SAFETY: Windows garantit `cbBuffer` octets lisibles jusqu'à `FreeContextBuffer`, appelé une seule fois.
    unsafe {
        let size = produced.cbBuffer as usize;
        let bytes = std::slice::from_raw_parts(produced.pvBuffer.cast(), size).to_vec();
        FreeContextBuffer(produced.pvBuffer);
        bytes
    }
}

impl Mechanism for Context {
    fn step(&mut self, challenge: Option<&[u8]>) -> Result<Vec<u8>> {
        let challenge = challenge.map(|token| buffer(SECBUFFER_TOKEN, token));
        let mut inputs: Vec<_> = challenge.into_iter().collect();
        // Dès le premier appel : Kerberos met la liaison dans son unique jeton.
        let binding = self.binding.as_deref();
        inputs.extend(binding.map(|data| buffer(SECBUFFER_CHANNEL_BINDINGS, data)));
        let input = described(&mut inputs);
        let input = if inputs.is_empty() {
            ptr::null()
        } else {
            &raw const input
        };
        let mut outputs = [buffer(SECBUFFER_TOKEN, &[])];
        outputs[0].pvBuffer = ptr::null_mut();
        let mut output = described(&mut outputs);
        let mut next = self.context.unwrap_or_default();
        // SAFETY: tampons et poignées vivants pendant l'appel ; Windows alloue la sortie, reprise juste après. Ni délégation, ni
        // authentification mutuelle.
        let status = unsafe {
            InitializeSecurityContextW(
                &self.credential,
                self.context.as_ref().map_or(ptr::null(), ptr::from_ref),
                self.target.as_ptr(),
                ISC_REQ_ALLOCATE_MEMORY,
                0,
                SECURITY_NATIVE_DREP,
                input,
                0,
                &mut next,
                &mut output,
                &mut 0,
                &mut 0,
            )
        };
        let [produced] = outputs;
        let token = take(produced);
        match check(status, &self.host, self.is_session)? {
            SEC_E_OK | SEC_I_CONTINUE_NEEDED => {
                self.context = Some(next);
                Ok(token)
            }
            // Aucun autre état n'est prévu pour NTLM et Negotiate.
            other => Err(Error::new(
                Code::LoginFailed,
                [("code", format!("{other:#010x}"))],
            )),
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: poignées obtenues de Windows, libérées une seule fois.
        unsafe {
            if let Some(context) = &self.context {
                DeleteSecurityContext(context);
            }
            FreeCredentialsHandle(&self.credential);
        }
    }
}
