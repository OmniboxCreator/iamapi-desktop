# Run from a Windows SDK developer shell with a code-signing certificate in CurrentUser\My.
param(
    [Parameter(Mandatory)][string]$File,
    [Parameter(Mandatory)][ValidatePattern('^[0-9A-Fa-f]{40}$')][string]$Thumbprint,
    [Parameter(Mandatory)][ValidatePattern('^https://')][string]$TimestampUrl
)
$ErrorActionPreference = 'Stop'
$certificate = Get-Item "Cert:\CurrentUser\My\$Thumbprint"
if (-not $certificate.HasPrivateKey -or $certificate.NotAfter -le (Get-Date)) {
    throw 'Missing private key or expired certificate'
}
$exe = (Resolve-Path -LiteralPath $File).Path
& signtool.exe sign /sha1 $Thumbprint /fd SHA256 /tr $TimestampUrl /td SHA256 $exe
if ($LASTEXITCODE -ne 0) { throw 'Signing failed' }
& signtool.exe verify /pa /all /v $exe
if ($LASTEXITCODE -ne 0) { throw 'Verification failed' }
$signature = Get-AuthenticodeSignature -FilePath $exe
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $Thumbprint -or -not $signature.TimeStamperCertificate) {
    throw 'Unexpected signer, missing timestamp or invalid signature'
}
Get-FileHash -Algorithm SHA256 $exe
