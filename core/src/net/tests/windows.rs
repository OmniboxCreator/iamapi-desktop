//! Fichiers PFX faits par Windows lui-même, avec un certificat jetable aussitôt retiré du magasin de l'utilisateur.

use super::*;
use crate::request::CertificateFiles;
use rustls::pki_types::CertificateDer;
use servers::{acceptor, next, witnessing};
use std::process::Command;

const HOST: &str = "serveur.test";
const PHRASE: &str = "Phrase de passe";

/// Les deux chiffrements que Windows propose, puis le certificat seul. Le retrait a lieu même après une erreur.
const RECIPE: &str = r"
$ErrorActionPreference = 'Stop'
$options = @{
  Subject = 'CN=Poste jetable IamApi'; CertStoreLocation = 'Cert:\CurrentUser\My'
  KeyExportPolicy = 'Exportable'; NotAfter = (Get-Date).AddDays(1)
}
if ($env:IAMAPI_KEY -eq 'EC') { $options.KeyAlgorithm = 'ECDSA_nistP256'; $options.CurveExport = 'CurveName' }
$certificate = New-SelfSignedCertificate @options
try {
  $phrase = ConvertTo-SecureString $env:IAMAPI_PHRASE -AsPlainText -Force
  foreach ($algorithm in 'TripleDES_SHA1', 'AES256_SHA256') {
    $file = Join-Path $env:IAMAPI_FOLDER ($algorithm + '.pfx')
    Export-PfxCertificate -Cert $certificate -FilePath $file -Password $phrase -CryptoAlgorithmOption $algorithm | Out-Null
  }
  Export-Certificate -Cert $certificate -FilePath (Join-Path $env:IAMAPI_FOLDER 'seul.cer') | Out-Null
} finally {
  # Windows en range aussi une copie, sans la clé, parmi les autorités intermédiaires.
  $left = { Get-ChildItem -Recurse 'Cert:\CurrentUser' | Where-Object Thumbprint -eq $certificate.Thumbprint }
  foreach ($one in & $left) {
    $path = $one.PSPath
    if ($one.HasPrivateKey) { Remove-Item -Path $path -DeleteKey } else { Remove-Item -Path $path }
  }
}
if (& $left) { throw 'certificat reste dans un magasin' }
";

fn made(key: &str) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let made = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", RECIPE])
        .env("IAMAPI_KEY", key)
        .env("IAMAPI_PHRASE", PHRASE)
        .env("IAMAPI_FOLDER", folder.path())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{said}");
    folder
}

#[tokio::test]
async fn a_pfx_exported_by_windows_is_presented() {
    let bench = Bench::new();
    for key in ["RSA", "EC"] {
        let folder = made(key);
        let alone = std::fs::read(folder.path().join("seul.cer")).unwrap();
        let alone = CertificateDer::from(alone);
        for algorithm in ["TripleDES_SHA1", "AES256_SHA256"] {
            let file = folder.path().join(format!("{algorithm}.pfx"));
            let own = bench.authority.identity(&[HOST]);
            // Auto-signé : il est sa propre autorité.
            let tls = acceptor(own, &["http/1.1"], Some(alone.clone()));
            let (port, mut shown) = witnessing(tls).await;
            let mut request = get(format!("https://{HOST}:{port}/"));
            request.certificates = vec![ClientCertificate {
                domain: HOST.to_owned(),
                files: Ok(CertificateFiles::Pkcs12(file)),
                passphrase: Secret::new(PHRASE),
            }];

            let exchange = bench.send(&request).await.unwrap();
            request.certificates[0].passphrase = Secret::new("devinette");
            let guessed = bench.failure(&request).await;

            assert_eq!(next(&mut shown).await.0, std::slice::from_ref(&alone));
            let client = &exchange.hops[0].tls.as_ref().unwrap().client;
            let expected = ClientIdentity {
                subject: "CN=Poste jetable IamApi".to_owned(),
                fingerprint: certificate::fingerprint(&alone),
            };
            assert_eq!(*client, ClientAuth::Sent(expected), "{key} {algorithm}");
            assert_eq!(guessed.code, Code::NetPassphraseWrong);
        }
    }
}
