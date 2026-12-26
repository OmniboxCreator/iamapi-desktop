//! NTLM hors de Windows, par la bibliothèque `sspi` : réponse NTLMv2, contrôle d'intégrité (MIC) et liaison de canal compris.

use super::binding::sec_channel_bindings;
use super::{Mechanism, Opening};
use crate::error::{Code, Error, Result};
use sspi::ntlm::NtlmConfig;
use sspi::{
    AuthIdentity, AuthIdentityBuffers, BufferType, ClientRequestFlags, CredentialUse,
    DataRepresentation, Ntlm, SecurityBuffer, Sspi, SspiImpl, Username,
};

/// shortcut: en HTTP clair, le nom du service manque au message 3. Un IIS qui l'exige (protection étendue « Exiger ») refuse ; en
/// HTTPS, la liaison de canal le remplace. À lever si la bibliothèque apprend à le mettre.
pub struct Context {
    ntlm: Ntlm,
    credentials: Option<AuthIdentityBuffers>,
    target: String,
    binding: Option<Vec<u8>>,
}

fn unreadable(cause: sspi::Error) -> Error {
    Error::new(Code::LoginChallenge, []).caused_by(cause)
}

impl Context {
    pub fn new(opening: Opening) -> Result<Self> {
        let Some((user, password)) = opening.account else {
            return Err(Error::new(Code::LoginNtlmSession, []));
        };
        let refused = |cause| Error::new(Code::LoginAccount, []).caused_by(cause);
        let identity = AuthIdentity {
            username: Username::parse(&user).map_err(refused)?,
            password: password.expose().to_owned().into(),
        };
        let mut ntlm = Ntlm::with_config(NtlmConfig::default());
        let acquired = ntlm
            .acquire_credentials_handle()
            .with_credential_use(CredentialUse::Outbound)
            .with_auth_data(&identity)
            .execute(&mut ntlm);
        Ok(Self {
            credentials: acquired.map_err(unreadable)?.credentials_handle,
            ntlm,
            target: format!("HTTP/{}", opening.host),
            binding: opening.binding.as_deref().map(sec_channel_bindings),
        })
    }
}

impl Mechanism for Context {
    fn step(&mut self, challenge: Option<&[u8]>) -> Result<Vec<u8>> {
        let token = challenge.unwrap_or_default().to_vec();
        let mut input = vec![SecurityBuffer::new(token, BufferType::Token)];
        let binding = self.binding.clone();
        input.extend(binding.map(|data| SecurityBuffer::new(data, BufferType::ChannelBindings)));
        let mut output = vec![SecurityBuffer::new(Vec::new(), BufferType::Token)];
        let mut builder = self
            .ntlm
            .initialize_security_context()
            .with_credentials_handle(&mut self.credentials)
            .with_context_requirements(ClientRequestFlags::empty())
            .with_target_data_representation(DataRepresentation::Native)
            .with_target_name(&self.target)
            .with_input(&mut input)
            .with_output(&mut output);
        let done = self.ntlm.initialize_security_context_impl(&mut builder);
        done.and_then(|mut done| done.resolve_to_result())
            .map_err(unreadable)?;
        Ok(output.swap_remove(0).buffer)
    }
}
