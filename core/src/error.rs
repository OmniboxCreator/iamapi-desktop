//! Erreurs à code stable.
//!
//! Le code sert de clé dans les catalogues de [`crate::i18n`] ; les paramètres complètent le texte.
//!
//! **Règle : un paramètre ne contient jamais de secret.** Il est affiché, journalisé et envoyé à
//! l'interface. N'y mettre que ce que le programme a produit (position, taille, limite, liste de
//! choix) ou un nom (fichier, champ, variable, hôte). Jamais une valeur de variable, d'en-tête ou de
//! corps, ni une URL, ni un extrait de fichier, ni le message d'une autre bibliothèque : ce message
//! va dans la cause, qui n'est ni traduite, ni affichée, ni sérialisée.

use serde::{Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

pub type Result<T> = std::result::Result<T, Error>;

/// Déclare les codes : nom, forme texte, paramètres. Tout ajout se fait dans la liste ci-dessous.
macro_rules! codes {
    ($($(#[$doc:meta])* $name:ident = $text:literal ($($param:literal),*)),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Code { $($(#[$doc])* $name),* }

        impl Code {
            pub const ALL: &'static [Self] = &[$(Self::$name),*];

            /// Forme texte, stable, clé des catalogues.
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$name => $text),* }
            }

            /// Noms des paramètres attendus par ce code.
            pub const fn params(self) -> &'static [&'static str] {
                match self { $(Self::$name => &[$($param),*]),* }
            }
        }
    };
}

// Un bloc par module, ouvert par son commentaire : deux branches n'écrivent pas au même endroit.
codes! {
    // -- model -- `path` : emplacement dans le fichier, en pointeur JSON (`/http/headers/0/name`).
    /// Le fichier entier n'est pas un objet « clé : valeur ».
    ModelRoot = "model.root" (),
    ModelObject = "model.object" ("path"),
    ModelList = "model.list" ("path"),
    ModelText = "model.text" ("path"),
    ModelBoolean = "model.boolean" ("path"),
    /// Entier positif au plus égal à `max`.
    ModelInteger = "model.integer" ("path", "max"),
    ModelChoice = "model.choice" ("path", "choices"),
    /// Une variable secrète porte sa valeur en clair dans le fichier.
    ModelSecretValue = "model.secret_value" ("path"),
    /// Authentification rangée dans `runtime`, comme le faisait Bruno 3.0.0-rc1.
    ModelRuntimeAuth = "model.runtime_auth" ("path"),

    // -- yaml -- `line` et `column` partent de 1 ; la colonne compte des caractères, pas des octets.
    YamlSyntax = "yaml.syntax" ("line", "column"),
    YamlDuplicateKey = "yaml.duplicate_key" ("line", "column"),
    /// YAML valide, mais sans équivalent JSON sûr : étiquette, clé composée, YAML 1.1, bombe d'alias…
    YamlUnsupported = "yaml.unsupported" ("line", "column"),
    /// Niveaux d'imbrication, dans un fichier ou dans l'objet à écrire.
    YamlTooDeep = "yaml.too_deep" ("max"),
    /// Texte lu ou à écrire : taille maximale en Mio, nombre maximal de valeurs.
    YamlTooLarge = "yaml.too_large" ("size", "values"),
    /// Le texte produit ne redonne pas l'objet voulu : rien ne doit être écrit.
    YamlNotReproduced = "yaml.not_reproduced" (),

    // -- store -- `path` : chemin relatif au dossier de la collection.
    /// Chemin qui sort du dossier de la collection ou entre dans `.git`, ou lien qui y mène.
    StoreOutside = "store.outside" ("path"),
    /// Nom que Windows réserve ou lit autrement : `aux.yml`, `a.yml:x`, `a.yml.`, `a\b.yml`.
    StoreName = "store.name" ("path"),
    /// Dossier absent, ou sans `opencollection.yml`.
    StoreNotCollection = "store.not_collection" (),
    /// Disque ou partage réseau qui ne répond pas.
    StoreUnreachable = "store.unreachable" (),
    StoreMissing = "store.missing" ("path"),
    /// Dossier, tube ou périphérique.
    StoreKind = "store.kind" ("path"),
    StoreRead = "store.read" ("path"),
    StoreWrite = "store.write" ("path"),
    /// Texte qui n'est pas en UTF-8, jusqu'au premier octet fautif.
    StoreEncoding = "store.encoding" ("path", "line", "column"),
    /// `iamapi.json` ne dit pas l'identité de la collection. Il n'est jamais remplacé en silence.
    StoreIdentity = "store.identity" (),
    /// Dossiers imbriqués.
    StoreTooDeep = "store.too_deep" ("path", "max"),
    /// Fichiers et dossiers, tous types confondus.
    StoreTooMany = "store.too_many" ("max"),
    /// Fichier au-delà de ce qui est lu pour un arbre : `max` Mio, ou `values` valeurs.
    StoreTooMuch = "store.too_much" ("path", "max", "values"),
    /// Lien au-delà des `max` noms lus pour suivre ceux de l'arbre.
    StoreTooManyLinks = "store.too_many_links" ("path", "max"),
    /// Lien vers un dossier qui le contient.
    StoreLoop = "store.loop" ("path"),
    /// Dossier où créer ou déplacer, disparu ou qui n'en est pas un.
    StoreParentMissing = "store.parent_missing" ("path"),
    /// Une collection existe déjà là où en créer une.
    StoreExists = "store.exists" (),
    /// Nom fait de seuls blancs.
    StoreBlankName = "store.blank_name" (),
    /// Dossier déplacé dans lui-même, requête parmi les environnements, environnement parmi les requêtes, ou geste sur le
    /// dossier des environnements.
    StorePlace = "store.place" ("path"),
    /// Lien à renommer, déplacer, dupliquer ou jeter, ou dossier dont le `folder.yml` en est un.
    StoreLink = "store.link" ("path"),
    /// Corbeille absente ou refusée. L'élément est toujours là.
    StoreNoTrash = "store.no_trash" ("path"),
    /// Écriture d'un import arrêtée par l'utilisateur.
    StoreCancelled = "store.cancelled" (),
    /// Limite du système atteinte : les changements sont cherchés toutes les `seconds` secondes.
    StoreWatchLimit = "store.watch_limit" ("seconds"),

    // -- vars --
    /// Variables qui se citent en boucle, dans l'ordre : `a → b → a`.
    VarsCycle = "vars.cycle" ("names"),
    /// Clé absente ou fichier .env ambigu. Aucune valeur ni ligne dans le diagnostic.
    VarsDotenv = "vars.dotenv" (),
    VarsDotenvKeys = "vars.dotenv_keys" ("names"),
    /// Source aléatoire du système indisponible.
    VarsRandom = "vars.random" (),
    /// Substitution démesurée : `mib` Mio de texte lu ou ajouté, ou `depth` variables imbriquées.
    VarsTooLarge = "vars.too_large" ("name", "mib", "depth"),

    // -- secrets --
    /// Ni trousseau du système, ni phrase de passe : rien n'est enregistré.
    SecretsNoKey = "secrets.no_key" (),
    /// Trousseau verrouillé, refusé ou en panne ; ou absent alors que le coffre en dépend.
    SecretsKeyring = "secrets.keyring" (),
    /// Le coffre existe, mais le trousseau n'a pas sa clé. Aucune autre n'est créée.
    SecretsKeyMissing = "secrets.key_missing" ("path"),
    SecretsPassphraseRequired = "secrets.passphrase_required" (),
    SecretsPassphraseWrong = "secrets.passphrase_wrong" (),
    /// Phrase de passe donnée pour un coffre que protège le trousseau.
    SecretsPassphraseUnused = "secrets.passphrase_unused" (),
    SecretsDamaged = "secrets.damaged" ("path"),
    /// Format plus récent que ce programme.
    SecretsVersion = "secrets.version" ("path"),
    /// Un autre processus écrit dans le coffre depuis trop longtemps.
    SecretsBusy = "secrets.busy" (),
    /// Collection copiée : l'utilisateur doit dire si les deux dossiers partagent leurs secrets.
    SecretsCopy = "secrets.copy" (),
    SecretsFile = "secrets.file" ("path"),
    /// Collection dans un dossier que le coffre ne sait pas nommer.
    SecretsFolderName = "secrets.folder_name" ("path"),
    /// L'enregistrement est refusé avant que le coffre ne dépasse `mib` Mio.
    SecretsTooLarge = "secrets.too_large" ("mib"),

    // -- request --
    RequestMissingVariables = "request.missing_variables" ("names"),
    /// Type de requête que cette version ne sait pas envoyer.
    RequestKind = "request.kind" ("kind"),
    RequestMethod = "request.method" (),
    RequestUrlScheme = "request.url_scheme" (),
    /// Nom d'utilisateur devant l'hôte (`http://nom:mot@hote`).
    RequestUrlCredentials = "request.url_credentials" (),
    RequestUrlHost = "request.url_host" (),
    /// Caractère qui couperait la ligne de requête, `encodeUrl` désactivé. Compté à partir de 1.
    RequestUrlCharacter = "request.url_character" ("position"),
    /// `position` : rang dans la liste de son niveau, lignes désactivées comprises.
    RequestHeaderName = "request.header_name" ("position"),
    /// Même défaut dans un en-tête hérité. `level` : nom du dossier, ou `opencollection.yml`.
    RequestHeaderNameInherited = "request.header_name_inherited" ("position", "level"),
    RequestHeaderValue = "request.header_value" ("name"),
    RequestAuthUnsupported = "request.auth_unsupported" ("kind"),
    /// Même chose, héritée. `path` : fichier qui la définit.
    RequestAuthUnsupportedInherited = "request.auth_unsupported_inherited" ("kind", "path"),
    RequestApiKeyName = "request.api_key_name" (),
    /// Corps d'un type inconnu, ou que le modèle n'a pas su lire.
    RequestBodyUnsupported = "request.body_unsupported" ("kind"),
    /// La limite multipart écrite dans `Content-Type` figure dans un champ : elle le couperait.
    RequestBoundary = "request.boundary" (),
    /// Fichier hors de la collection, ou caché, et pas autorisé : l'interface peut proposer de l'autoriser.
    /// `path` : emplacement réel, liens suivis, sauf s'il vient d'un secret.
    RequestFileOutside = "request.file_outside" ("path"),
    RequestFileMissing = "request.file_missing" ("path"),
    /// Dossier, tube ou périphérique.
    RequestFileKind = "request.file_kind" ("path"),
    /// Coffre, réglages, brouillons ou réponses d'IamApi : aucun accord ne permet de les envoyer.
    RequestFileData = "request.file_data" ("path"),
    /// Certificat client dont le fichier n'est pas indiqué. `domain` : tel qu'écrit dans la collection.
    RequestCertificateFile = "request.certificate_file" ("domain"),
    /// Comme `request.file_outside`, pour un certificat client : l'accord est distinct, et ne permet pas d'envoyer le
    /// fichier. `path` : fichier à autoriser.
    RequestCertificateOutside = "request.certificate_outside" ("path"),
    RequestProxyProtocol = "request.proxy_protocol" ("choices"),
    /// Hôte vide, ou que l'analyseur d'adresses refuse.
    RequestProxyHost = "request.proxy_host" (),
    RequestProxyPort = "request.proxy_port" (),

    // -- net -- `host` et `port` : serveur ou proxy joint.
    // Un certificat est public : son titulaire, son émetteur et ses noms peuvent être cités.
    /// Schéma, hôte ou port illisible, ou identifiants écrits dans l'URL.
    NetUrl = "net.url" (),
    NetMethod = "net.method" (),
    /// `position` : rang de l'octet refusé dans le chemin et la requête, à partir de 1.
    NetTarget = "net.target" ("position"),
    /// `position` : rang de l'en-tête dans la requête envoyée, à partir de 1.
    NetHeaderName = "net.header_name" ("position"),
    NetHeaderValue = "net.header_value" ("name"),
    NetFileRead = "net.file_read" ("path"),
    /// Tailles en octets.
    NetFileChanged = "net.file_changed" ("path", "expected", "actual"),
    NetDns = "net.dns" ("host"),
    NetRefused = "net.refused" ("host", "port"),
    NetUnreachable = "net.unreachable" ("host", "port"),
    /// Variable d'environnement dont la valeur n'est pas une adresse de proxy.
    NetProxyVariable = "net.proxy_variable" ("name"),
    /// Réglages Internet de Windows.
    NetProxySettings = "net.proxy_settings" (),
    /// Script de configuration du proxy (PAC) : ce qui l'a empêché de servir. La requête part quand même, par la source suivante.
    /// `place` : son serveur ou son fichier.
    NetProxyScriptUnread = "net.proxy_script_unread" ("place"),
    NetProxyScriptFailed = "net.proxy_script_failed" (),
    NetProxyScriptTimeout = "net.proxy_script_timeout" ("seconds"),
    /// Sa réponse ne nomme aucun proxy lisible.
    NetProxyScriptAnswer = "net.proxy_script_answer" (),
    /// Ni le proxy que désigne le script, `hôte:port`, ni le serveur en connexion directe ne se laissent joindre.
    NetProxyScriptDown = "net.proxy_script_down" ("host", "proxy"),
    /// Connexion directe sans succès, faute d'avoir pu demander son proxy à un script.
    NetUnrouted = "net.unrouted" ("host"),
    /// Hôte illisible dans le proxy saisi à la main.
    NetProxyHost = "net.proxy_host" (),
    NetProxyUnreachable = "net.proxy_unreachable" ("host", "port"),
    NetProxyAuth = "net.proxy_auth" (),
    NetProxyStatus = "net.proxy_status" ("status"),
    NetProxyDenied = "net.proxy_denied" ("host", "port"),
    NetProxyTarget = "net.proxy_target" ("host", "port"),
    NetProxyProtocol = "net.proxy_protocol" (),
    NetTrustStore = "net.trust_store" (),
    // Fichiers d'une autorité ajoutée ou d'un certificat client.
    /// Absent, interdit, trop gros, ou pas un fichier ordinaire.
    NetCertificateFile = "net.certificate_file" ("path"),
    NetCertificateFormat = "net.certificate_format" ("path"),
    NetCertificateMissing = "net.certificate_missing" ("path"),
    NetNotAuthority = "net.not_authority" ("path", "subject"),
    /// Écriture ou chiffrement qu'une conversion règle. Une clé d'un type inconnu vaut `net.key_type`.
    NetKeyFormat = "net.key_format" ("path"),
    NetKeyType = "net.key_type" ("path"),
    NetKeyMissing = "net.key_missing" ("path"),
    /// Aucun certificat ne correspond à la clé de ce fichier.
    NetKeyMismatch = "net.key_mismatch" ("path"),
    NetPassphraseMissing = "net.passphrase_missing" ("path"),
    NetPassphraseWrong = "net.passphrase_wrong" ("path"),
    // Défauts d'un certificat : `address` est l'adresse IP jointe, celle du proxy s'il y en a un ; `issuer`
    // et `fingerprint` (SHA-256) sont ceux du certificat en cause ; `date` est en RFC 3339, temps universel.
    NetTlsExpired = "net.tls_expired" ("host", "port", "address", "issuer", "fingerprint", "subject", "date"),
    NetTlsNotYetValid = "net.tls_not_yet_valid" ("host", "port", "address", "issuer", "fingerprint", "subject", "date"),
    NetTlsWrongName = "net.tls_wrong_name" ("host", "port", "address", "issuer", "fingerprint", "names"),
    /// Aucun nom de serveur dans le certificat, pas même un autre : l'ajouter aux autorités n'y changerait rien.
    NetTlsNoName = "net.tls_no_name" ("host", "port", "address", "issuer", "fingerprint", "subject"),
    /// Auto-signé sans être une autorité : `net.not_authority` en refuserait l'ajout.
    NetTlsSelfSigned = "net.tls_self_signed" ("host", "port", "address", "issuer", "fingerprint", "subject"),
    /// Auto-signé et autorité : il suffit de l'ajouter.
    NetTlsOwnAuthority = "net.tls_own_authority" ("host", "port", "address", "issuer", "fingerprint", "subject"),
    /// `issuer` : l'autorité qui manque.
    NetTlsUnknownIssuer = "net.tls_unknown_issuer" ("host", "port", "address", "issuer", "fingerprint"),
    NetTlsRevoked = "net.tls_revoked" ("host", "port", "address", "issuer", "fingerprint"),
    /// Autre défaut du certificat ; la cause le précise.
    NetTlsCertificate = "net.tls_certificate" ("host", "port", "address", "issuer", "fingerprint"),
    /// Le port répond, mais pas en TLS.
    NetTlsAbsent = "net.tls_absent" ("host", "port"),
    NetTlsVersion = "net.tls_version" ("host"),
    /// Demandé, et aucun certificat ne vise cet hôte, ou sa clé n'est pas d'un type que le serveur accepte.
    NetTlsClientCertificate = "net.tls_client_certificate" ("host"),
    /// Le certificat client présenté est refusé. `reason` : nom de l'alerte dans la RFC 8446, tel que `UnknownCA`.
    NetTlsClientRefused = "net.tls_client_refused" ("host", "subject", "fingerprint", "reason"),
    /// Requête refusée ou coupée après une négociation où aucun certificat client n'a été demandé : le serveur le réclame
    /// peut-être trop tard. Voir `Hop::unasked`.
    NetTlsClientUnasked = "net.tls_client_unasked" ("host"),
    /// Alerte TLS sans raison précise : le serveur n'en dit pas plus.
    NetTlsRefused = "net.tls_refused" ("host"),
    /// Données chiffrées invalides, reçues après une négociation réussie.
    NetTlsDamaged = "net.tls_damaged" ("host"),
    /// Requête en clair vers un port TLS, serveur ou proxy.
    NetTlsExpected = "net.tls_expected" (),
    NetTls = "net.tls" ("host"),
    NetClosed = "net.closed" (),
    NetMalformedResponse = "net.malformed_response" (),
    /// `reason` : nom du motif dans la RFC 9113, tel que `HTTP_1_1_REQUIRED`.
    NetHttp2Refused = "net.http2_refused" ("reason"),
    NetRedirectLimit = "net.redirect_limit" ("max"),
    NetRedirectLoop = "net.redirect_loop" (),
    /// Adresse illisible, ou autre que http et https.
    NetRedirectTarget = "net.redirect_target" (),
    /// Le corps porte un secret, et la redirection l'emmènerait vers `server`, que l'utilisateur n'a pas accepté pour lui.
    NetRedirectSecret = "net.redirect_secret" ("server"),
    NetDecode = "net.decode" ("encoding"),
    /// Trop de codages superposés dans `Content-Encoding`.
    NetEncodings = "net.encodings" ("max"),
    /// Limite en octets, voir `ClientOptions::max_decompressed`.
    NetDecompressedSize = "net.decompressed_size" ("limit"),
    /// Cookies envoyés et reçus, toutes étapes réunies : trop pour les masquer dans la réponse. `host` : celui de l'étape
    /// qui dépasse, peut-être après une redirection.
    NetCookiesSize = "net.cookies_size" ("host", "limit"),
    /// Même limite, déjà dépassée par les cookies à envoyer : personne n'a été contacté.
    NetCookiesUnsent = "net.cookies_unsent" ("host", "limit"),
    NetStore = "net.store" (),
    /// Un code par phase : le texte la nomme dans chaque langue.
    /// Avant tout contact : ouvrir la clé d'un certificat client peut prendre du temps.
    NetTimeoutCertificate = "net.timeout_certificate" ("seconds"),
    NetTimeoutDns = "net.timeout_dns" ("seconds"),
    NetTimeoutConnect = "net.timeout_connect" ("seconds"),
    NetTimeoutProxy = "net.timeout_proxy" ("seconds"),
    NetTimeoutTls = "net.timeout_tls" ("seconds"),
    NetTimeoutSend = "net.timeout_send" ("seconds"),
    NetTimeoutWait = "net.timeout_wait" ("seconds"),
    NetTimeoutDownload = "net.timeout_download" ("seconds"),

    // -- cookies -- Refus d'un cookie saisi par l'utilisateur ; celui d'un serveur est ignoré, sans erreur.
    CookiesName = "cookies.name" (),
    CookiesValue = "cookies.value" (),
    /// Domaine illisible, ou suffixe public (`com`, `co.uk`) sans « à cet hôte seul ».
    CookiesDomain = "cookies.domain" (),
    CookiesPath = "cookies.path" (),
    /// Nom qui promet plus que ce que disent les attributs. `prefix` : `__Host-` ou `__Secure-`.
    CookiesPrefix = "cookies.prefix" ("prefix"),
    /// `SameSite=None` sans `Secure`.
    CookiesSameSite = "cookies.same_site" (),
    /// Nom et valeur réunis, en octets.
    CookiesTooLarge = "cookies.too_large" ("max"),
    /// Valeur à garder, d'un cookie qui n'est plus dans le bocal.
    CookiesMissing = "cookies.missing" (),

    // -- oauth --
    /// Champ de la configuration laissé vide, sous son nom dans le fichier.
    OauthMissing = "oauth.missing" ("field"),
    /// Adresse d'un serveur OAuth 2.0 : `http` ou `https`, un hôte, aucun identifiant.
    OauthUrlScheme = "oauth.url_scheme" (),
    /// Adresse de retour ailleurs que sur ce poste, ou autrement qu'en `http`.
    OauthCallbackUrl = "oauth.callback_url" (),
    /// Port de l'adresse de retour déjà pris, ou réservé par le système.
    OauthPort = "oauth.port" ("port"),
    /// Paramètre de la demande d'autorisation placé ailleurs que dans l'adresse : le navigateur du système
    /// n'enverrait pas les autres.
    OauthAuthorizationParameter = "oauth.authorization_parameter" (),
    /// Aucun retour du navigateur.
    OauthTimeout = "oauth.timeout" ("seconds"),
    /// `reason` : code de la norme, tel que `access_denied` ; `?` pour tout autre texte du serveur.
    OauthRefused = "oauth.refused" ("reason"),
    OauthStatus = "oauth.status" ("status"),
    OauthResponse = "oauth.response" (),
    /// Jetons d'une réponse, réunis, en octets : trop pour les masquer ensuite.
    OauthTokenSize = "oauth.token_size" ("limit"),
    /// Le jeton à envoyer est l'`id_token`, et le serveur n'en a pas donné.
    OauthIdToken = "oauth.id_token" (),
    /// Aucun jeton valide, et rien ne permet d'en demander un maintenant.
    OauthTokenNeeded = "oauth.token_needed" (),

    // -- login -- Digest, NTLM et Kerberos, auprès d'un serveur ou d'un proxy.
    /// L'utilisateur n'a pas accepté que sa session réponde à ce serveur ou à ce proxy. `scheme` : `https` ou `http` ; `host` :
    /// `hôte:port`, ou `•••` s'il vient d'un secret. L'accord s'écrit avec les deux, `https://hôte:port`. Rien n'est parti.
    LoginSessionUnconfirmed = "login.session_unconfirmed" ("scheme", "host"),
    /// Bibliothèque Kerberos absente de ce système.
    LoginLibrary = "login.library" (),
    /// Ni ticket dans le cache, ni compte saisi.
    LoginTicketMissing = "login.ticket_missing" (),
    LoginTicketExpired = "login.ticket_expired" (),
    /// Session Windows sans identifiants : service, tâche planifiée, connexion par clé. Ou nom de ce poste dans l'adresse, et défi venu
    /// d'un autre : Windows (décembre 2026) y voit une session relayée, .NET compris.
    LoginSessionMissing = "login.session_missing" (),
    /// Sous Linux, NTLM n'a pas de session ouverte à employer.
    LoginNtlmSession = "login.ntlm_session" (),
    /// `host` : nom absent du royaume Kerberos, sans port ; `•••` s'il vient d'un secret.
    LoginServerUnknown = "login.server_unknown" ("host"),
    LoginClock = "login.clock" (),
    /// Le serveur a lu le ticket et l'a refusé, sans que l'horloge ni l'expiration soient en cause.
    LoginTicketRefused = "login.ticket_refused" ("host"),
    /// Le contrôleur de domaine refuse le nom ou le mot de passe. Un serveur, lui, répond 401.
    LoginAccount = "login.account" (),
    /// Compte verrouillé ou désactivé, ou mot de passe à changer.
    LoginAccountClosed = "login.account_closed" (),
    /// Domaine inconnu, ou dont aucun contrôleur ne répond.
    LoginDomain = "login.domain" (),
    /// Message d'authentification illisible.
    LoginChallenge = "login.challenge" (),
    /// Autre refus du système. `code` : son numéro, en hexadécimal.
    LoginFailed = "login.failed" ("code"),
    /// Connexion fermée entre deux messages qui devaient y passer tous les deux.
    LoginClosed = "login.closed" (),
    /// `offered` : méthodes que le proxy propose, sans celle qui est réglée.
    LoginProxyMethod = "login.proxy_method" ("offered"),
    LoginTimeout = "login.timeout" ("seconds"),

    // -- signatures --
    /// Champ de l'authentification laissé vide, sous son nom dans le fichier.
    SignaturesMissing = "signatures.missing" ("field"),
    /// Clé privée d'OAuth 1.0 : fichier illisible, ou autre chose qu'une clé RSA en PEM sans mot de passe.
    SignaturesKey = "signatures.key" (),
    /// OAuth 1.0 dans le corps, qui n'est pas un formulaire ; ou formulaire lu dans un fichier, donc hors de la signature.
    SignaturesForm = "signatures.form" (),
    /// Ni écrit, ni déduit de l'hôte.
    SignaturesAwsService = "signatures.aws_service" (),
    /// `name` : profil absent des fichiers d'AWS de ce poste.
    SignaturesAwsProfile = "signatures.aws_profile" ("name"),
    /// L'utilisateur n'a pas accepté que ce profil signe pour `host`, `https://hôte:port` du serveur joint ou de l'en-tête `Host`.
    /// Rien n'est lu ni envoyé.
    SignaturesAwsUnconfirmed = "signatures.aws_unconfirmed" ("name", "host"),
    /// Profil sans clés écrites : rôle, SSO, programme.
    SignaturesAwsKeys = "signatures.aws_keys" ("name"),
    SignaturesAwsFile = "signatures.aws_file" ("path"),
    /// `baseURL` d'EdgeGrid.
    SignaturesBaseUrl = "signatures.base_url" (),
    /// Le système n'a pas donné de nombre au hasard.
    SignaturesRandom = "signatures.random" (),

    // -- run -- `path` : fichier d'où vient le défaut.
    RunFile = "run.file" ("path"),
    /// Fichier dont dépend la requête, illisible ; la cause dit pourquoi.
    RunDocument = "run.document" ("path"),
    /// Même chose, position connue.
    RunDocumentLine = "run.document_line" ("path", "line", "column"),
    /// Champ hérité, d'un type inattendu. `field` : pointeur JSON.
    RunField = "run.field" ("path", "field"),
    RunEnvironment = "run.environment" ("name"),
    /// `name`, cité par `extends` dans l'environnement `child`.
    RunEnvironmentParent = "run.environment_parent" ("name", "child"),
    /// Environnements qui s'étendent en boucle, dans l'ordre : `a → b → a`.
    RunEnvironmentCycle = "run.environment_cycle" ("names"),

    // -- script --
    /// L'enfant n'a pas pu être lancé.
    ScriptRestricted = "script.restricted" (),
    ScriptSkipped = "script.skipped" (),
    ScriptServer = "script.server" ("server"),
    ScriptEngine = "script.engine" (),
    /// Erreur que le script n'a pas attrapée. Son message n'est pas ici : `script::Failure` le porte, masqué.
    ScriptException = "script.exception" (),
    ScriptTimeout = "script.timeout" ("seconds"),
    /// Limite du moteur.
    ScriptMemory = "script.memory" (),
    /// Appels imbriqués.
    ScriptStack = "script.stack" (),
    /// Le script attend une promesse que rien ne tiendra.
    ScriptStalled = "script.stalled" (),
    /// L'enfant est mort : mémoire du processus épuisée, ou défaut du moteur.
    ScriptCrashed = "script.crashed" (),
    /// L'enfant a envoyé autre chose que ce qui est attendu.
    ScriptProtocol = "script.protocol" (),
    /// Corps d'une réponse, ou module, trop grand pour un script.
    ScriptBodyTooLarge = "script.body_too_large" ("mib"),
    /// Requête, ou état laissé par le script.
    ScriptTooLarge = "script.too_large" ("mib"),
    /// Envois et minuteries.
    ScriptPending = "script.pending" ("max"),
    ScriptTests = "script.tests" ("max"),
    /// Test commencé, jamais fini.
    ScriptTestUnfinished = "script.test_unfinished" (),
    /// Ce que le script a fait de `req` n'est pas une requête.
    ScriptUnreadable = "script.unreadable" (),
    /// `bru.sendRequest` : méthode qu'aucun navigateur n'accorde non plus à un script.
    ScriptMethod = "script.method" ("method"),
    /// À signaler : la suite du journal est perdue.
    ScriptJournal = "script.journal" ("mib", "max"),
    /// À signaler : trop de texte secret écrit par le script pour être masqué, donc rien n'est montré.
    ScriptSecrets = "script.secrets" ("kib"),
    /// Cookies lus et écrits par le script : trop de texte pour le masquer.
    ScriptCookies = "script.cookies" ("kib"),
    ScriptCookieDomain = "script.cookie_domain" ("domain"),
    /// `bru.setSecretVar` : la collection ne déclare pas ce secret, ou le lit dans un coffre externe.
    ScriptSecretUnknown = "script.secret_unknown" ("name"),
    /// L'utilisateur n'a pas accepté que des scripts changent ce secret.
    ScriptSecretRefused = "script.secret_refused" ("name"),
    /// À signaler. `name` : fonction appelée avec une langue ou un fuseau, sans effet dans QuickJS.
    ScriptLocale = "script.locale" ("name"),
    /// Fonction ou variable dynamique de Bruno, pas encore écrite ici.
    ScriptAbsent = "script.absent" ("name"),
    /// `bru.runRequest` : `problem` dit pourquoi la requête appelée n'a pas abouti, masqué.
    ScriptCalled = "script.called" ("path", "problem"),
    /// `chain` : requêtes en cours, de la première appelée à la dernière.
    ScriptCallDepth = "script.call_depth" ("max", "chain"),
    ScriptCalls = "script.calls" ("max"),
    /// Un script de la requête appelée a échoué, ou un de ses tests : elle n'est pas partie.
    ScriptCalledStopped = "script.called_stopped" (),
    /// Après un refus : rien d'autre ne part, même si le script l'a tu.
    ScriptRefused = "script.refused" (),
    /// Les scripts ont trop écrit pour le passer à la requête appelée.
    ScriptSession = "script.session" (),
    ScriptLibrary = "script.library" ("name"),
    ScriptVariableName = "script.variable_name" ("name"),
    /// `name` : ce qui est écrit dans `require`.
    ScriptModuleMissing = "script.module_missing" ("name"),
    ScriptModuleOutside = "script.module_outside" ("name"),
    /// Fichier caché, ou autre que `.js`, `.cjs` ou `.json`.
    ScriptModuleKind = "script.module_kind" ("name"),

    // -- convert -- Mise en forme d'un corps de requête ou d'une réponse.
    /// Position dans le texte écrit, à partir de 1, en caractères : l'endroit fautif, ou le dernier caractère de ce
    /// après quoi il manque quelque chose. `expected` : `value`, `name`, `colon`, `comma`, `quote`, `brace`,
    /// `bracket`, `no_comma` (virgule en trop), `end` (texte en trop) ; en XML, `quote`, `end` ou `tag` (balise mal
    /// écrite, ou pas fermée).
    ConvertSyntax = "convert.syntax" ("line", "column", "expected"),
    /// Une fois mis en forme, le texte dépasserait `mib` Mio.
    ConvertTooLarge = "convert.too_large" ("mib"),

    // -- import -- Fichier à importer, puis raisons d'une ligne du rapport. Leurs paramètres viennent d'un fichier reçu :
    // un nom, jamais une valeur, abrégé.
    ImportRead = "import.read" (),
    /// Fichier de plus de `mib` Mio, ou de plus de `values` valeurs.
    ImportTooLarge = "import.too_large" ("mib", "values"),
    /// Requêtes et dossiers.
    ImportTooMany = "import.too_many" ("max"),
    ImportTooDeep = "import.too_deep" ("max"),
    /// Valeurs sensibles de tout le fichier.
    ImportTooManySecrets = "import.too_many_secrets" ("max"),
    /// JSON invalide ou coupé. À partir de 1, en caractères.
    ImportSyntax = "import.syntax" ("line", "column"),
    ImportFormat = "import.format" (),
    /// Collection Postman au format 1.
    ImportOldFormat = "import.old_format" (),
    /// Export de tout un compte Postman.
    ImportArchive = "import.archive" (),
    /// Plan inconnu ou déjà appliqué : l'application le dit.
    ImportGone = "import.gone" (),
    /// `name` : `Pre-request` ou `Tests`. Rien n'en est repris.
    ImportScript = "import.script" ("name"),
    /// Repris en commentaire. `calls` : appels sans équivalent, sans aucune valeur.
    ImportScriptCalls = "import.script_calls" ("name", "calls"),
    /// `pm.execution.runRequest` : l'export de Postman ne dit pas quelle requête a cet identifiant.
    ImportScriptRequest = "import.script_request" ("name"),
    ImportScriptSecret = "import.script_secret" ("name"),
    /// Le script marche : il lit au coffre la valeur qui y était écrite.
    ImportScriptVault = "import.script_vault" ("name"),
    ImportScriptSyntax = "import.script_syntax" ("name"),
    /// `names` : variables qui tiennent lieu de secrets du coffre de Postman.
    ImportVaultNames = "import.vault_names" ("names"),
    /// Un environnement les cite sans les déclarer : c'est à la collection.
    ImportVaultCited = "import.vault_cited" ("names"),
    /// Le script marche si l'utilisateur déclare les secrets dont il calcule le nom.
    ImportVaultComputed = "import.vault_computed" ("name"),
    /// Exemple de réponse illisible.
    ImportExample = "import.example" (),
    ImportDynamic = "import.dynamic" ("name"),
    /// Variable citée, que la source ne définit pas : elle prendra la valeur de la collection.
    ImportVariable = "import.variable" ("name"),
    /// Variable d'un environnement importé, qui passe avant un secret de la collection.
    ImportShadows = "import.shadows" ("name"),
    /// En-têtes par défaut de la destination, qui partiront avec ce qu'elle reçoit.
    ImportHeaders = "import.headers" (),
    ImportFile = "import.file" ("path"),
    ImportAuth = "import.auth" ("type"),
    ImportProtocol = "import.protocol" ("type"),
    /// Partie de la requête dont la forme n'est pas celle attendue.
    ImportUnreadable = "import.unreadable" ("name"),
    /// Réglage ou champ qui change l'envoi, sans équivalent.
    ImportSetting = "import.setting" ("name"),
    /// Contrôle du certificat coupé dans la source.
    ImportInsecure = "import.insecure" (),
    /// Corps que l'outil d'origine n'envoyait pas.
    ImportBodyUnsent = "import.body_unsent" (),
    /// Adresse dont le texte et les morceaux se contredisent.
    ImportAddress = "import.address" (),
    /// Identifiants écrits dans l'adresse d'une requête qui a déjà son authentification.
    ImportAddressAccount = "import.address_account" (),
    ImportCurlOption = "import.curl_option" ("option"),
    /// `-L` avec `-X` : curl garde la méthode écrite, `net` suit la règle des navigateurs.
    ImportCurlRedirect = "import.curl_redirect" (),
    /// Version de HTTP demandée par cette option.
    ImportCurlVersion = "import.curl_version" ("option"),
    /// `hôte:port`.
    ImportCurlProxy = "import.curl_proxy" ("proxy"),
    /// Ce que le terminal aurait remplacé. `name` : `$HOME`, `$(…)`.
    ImportCurlShell = "import.curl_shell" ("name"),
    /// Texte après la première commande.
    ImportCurlRest = "import.curl_rest" (),
    /// Plusieurs adresses : la première seule est reprise.
    ImportCurlAddresses = "import.curl_addresses" (),
    /// Accolades ou crochets que curl développe en plusieurs adresses.
    ImportCurlPattern = "import.curl_pattern" (),
    /// `-d @fichier` : curl en retire les fins de ligne.
    ImportCurlLines = "import.curl_lines" ("path"),
    /// Octets qui ne sont pas du texte.
    ImportCurlBytes = "import.curl_bytes" (),

    // -- view --
    /// Réponse illisible, ou vue qui n'a pas pu être écrite.
    ViewFile = "view.file" (),
    ViewCancelled = "view.cancelled" (),

    // -- series -- Fichier de données : `line` part de 1, une colonne ou un objet se cite par son rang, jamais par son contenu.
    SeriesDataRead = "series.data_read" (),
    /// Ni `.csv`, ni `.json`.
    SeriesDataKind = "series.data_kind" (),
    SeriesDataTooLarge = "series.data_too_large" ("mib"),
    SeriesDataTooMany = "series.data_too_many" ("max"),
    /// Aucune ligne, ou l'en-tête seul.
    SeriesDataEmpty = "series.data_empty" (),
    SeriesDataEncoding = "series.data_encoding" ("line"),
    /// Guillemet jamais fermé, suivi de texte, ou au milieu d'une valeur qui n'est pas entre guillemets.
    SeriesDataQuote = "series.data_quote" ("line"),
    SeriesDataBlank = "series.data_blank" ("line"),
    SeriesDataColumns = "series.data_columns" ("line", "found", "expected"),
    SeriesDataUnnamed = "series.data_unnamed" ("line", "column"),
    SeriesDataTwice = "series.data_twice" ("line", "column"),
    SeriesDataSyntax = "series.data_syntax" ("line", "column"),
    /// JSON qui n'est pas une liste, puis élément de cette liste qui n'est pas un objet.
    SeriesDataList = "series.data_list" (),
    SeriesDataItem = "series.data_item" ("rank"),
    /// Bilan qui n'a pas pu être écrit.
    SeriesReport = "series.report" (),

    // -- external -- Coffres d'entreprise. Le coffre et l'emplacement sont dans `external::Failure`, qui accompagne ces erreurs.
    /// L'appelant n'a pas de lecteur pour ce secret. Le coffre local ne peut pas le fournir.
    ExternalUnavailable = "external.unavailable" ("name"),
    /// Fournisseur que cette version ne sait pas lire. `provider` : tel que le format le nomme.
    ExternalProvider = "external.provider" ("provider"),
    /// Aucun coffre de cette sorte n'est réglé sur ce poste.
    ExternalNone = "external.none" ("provider"),
    /// Il y en a, mais l'utilisateur n'en a accepté aucun pour cet environnement.
    ExternalUnconfirmed = "external.unconfirmed" ("provider"),
    /// Plusieurs sont acceptés : rien ne dit lequel.
    ExternalSeveral = "external.several" ("names"),
    /// Liste des coffres de ce poste, illisible.
    ExternalSettings = "external.settings" ("path"),
    ExternalAddress = "external.address" (),
    /// Ni jeton, ni mot de passe pour ce coffre dans le coffre local.
    ExternalCredential = "external.credential" (),
    /// Chemin ou référence `op://` mal écrit.
    ExternalLocation = "external.location" (),
    ExternalLogin = "external.login" (),
    /// Jeton expiré, révoqué ou inconnu du serveur.
    ExternalToken = "external.token" (),
    ExternalDenied = "external.denied" (),
    ExternalSealed = "external.sealed" (),
    ExternalMissing = "external.missing" (),
    /// Le secret est là, mais pas cette clé.
    ExternalKey = "external.key" ("key"),
    /// Ce chemin mène ailleurs que dans un moteur KV, ou nul ne sait où.
    ExternalEngine = "external.engine" (),
    /// Redirection vers un serveur que l'utilisateur n'a pas réglé. L'adresse n'est pas citée : le serveur l'écrit après avoir reçu
    /// le jeton, et peut l'y mettre.
    ExternalRedirect = "external.redirect" (),
    ExternalStatus = "external.status" ("status"),
    ExternalAnswer = "external.answer" (),
    /// Programme `op` introuvable, ou qui ne se lance pas.
    ExternalProgram = "external.program" (),
    /// Dans la collection ou le dossier courant, chemin relatif, ou pas un programme.
    ExternalProgramPlace = "external.program_place" (),
    ExternalProgramFailed = "external.program_failed" ("status"),
    ExternalTimeout = "external.timeout" ("seconds"),
    /// Valeur qui n'est pas du texte, ou de plus de `max` Mio.
    ExternalValue = "external.value" ("max"),

    // -- series --
    /// Suite demandée par un script. Déjà masquée, voir `run::Runs`.
    SeriesStep = "series.step" ("name"),
    SeriesJumps = "series.jumps" ("max"),
    /// Statut de 400 ou plus, quand on a demandé qu'il soit un échec.
    SeriesStatus = "series.status" ("status"),
    /// En vol quand la série s'est arrêtée.
    SeriesCut = "series.cut" (),
    /// Ni requête, ni dossier.
    SeriesAbsent = "series.absent" ("path"),

    // -- cli -- Textes de la commande `iamapi`, avertissements compris.
    /// `program` : le nom sous lequel la commande est lancée.
    CliUsage = "cli.usage" ("program"),
    CliOption = "cli.option" ("name"),
    CliOptionValue = "cli.option_value" ("name"),
    CliOptionGlobals = "cli.option_globals" (),
    CliOptionVariable = "cli.option_variable" (),
    /// Valeur donnée à une option qui n'en attend pas : `--insecure=false`.
    CliOptionAlone = "cli.option_alone" ("name"),
    /// Entier hors de ces bornes, ou autre chose qu'un entier.
    CliOptionNumber = "cli.option_number" ("name", "min", "max"),
    /// Deux options qui se contredisent.
    CliOptionConflict = "cli.option_conflict" ("name", "other"),
    /// Option sans effet sans l'une de celles-ci.
    CliOptionNeeds = "cli.option_needs" ("name", "others"),
    /// Option de série sans effet sur une requête seule ; à l'inverse, `--output` pour une série.
    CliOptionSeries = "cli.option_series" ("name"),
    CliOptionSingle = "cli.option_single" ("name"),
    /// Ce qu'il faut écrire pour que la requête lise ces clés du `.env`.
    CliDotenv = "cli.dotenv" ("options"),
    /// Deux rapports dans un seul fichier.
    CliOptionSameFile = "cli.option_same_file" ("path"),
    CliNoFile = "cli.no_file" (),
    CliManyFiles = "cli.many_files" (),
    /// Chemins d'une série, hors de toute collection ou de deux collections.
    CliNoCollection = "cli.no_collection" ("path"),
    CliCollections = "cli.collections" ("path", "other"),
    /// Comment faire échouer les réponses 400 ou plus que rien ne vérifie.
    CliUnchecked = "cli.unchecked" (),
    /// Sous-dossiers, pages et scripts seuls qu'une série ne joue pas.
    CliAside = "cli.aside" ("count", "paths"),
    /// Lien posé hors de toute collection vers `target`, un fichier d'une collection.
    CliLink = "cli.link" ("path", "target"),
    /// Collection employée. `path` : son fichier principal.
    CliCollection = "cli.collection" ("path"),
    /// Proxy écrit dans la collection, `hôte:port`, que l'utilisateur n'a pas accepté.
    CliProxy = "cli.proxy" ("proxy", "path"),
    /// Même chose, un secret dans cette adresse : la commande à recopier serait masquée.
    CliProxySecret = "cli.proxy_secret" ("proxy", "path"),
    /// Suite de `signatures.aws_unconfirmed` : l'option à ajouter.
    CliAwsProfile = "cli.aws_profile" ("name", "host"),
    /// Aucun accord de ce poste ne laisse le secret `name` partir vers `server`, `•••` s'il vient lui-même d'un secret.
    CliServer = "cli.server" ("name", "server"),
    CliScriptServer = "cli.script_server" ("server"),
    CliTokenServer = "cli.token_server" ("server"),
    /// Suite de `cli.server` et de `net.redirect_secret` : l'option à ajouter.
    CliHost = "cli.host" ("server"),
    /// Suite de `script.secret_refused` : l'option à ajouter.
    CliSecretWrite = "cli.secret_write" ("name"),
    /// Des scripts ont préparé une page (`bru.visualize('html')`) : la commande ne la montre pas.
    CliPage = "cli.page" (),
    /// Un script range un secret dans une collection que l'application n'a encore jamais identifiée.
    CliUnidentified = "cli.unidentified" (),
    /// Suite de `login.session_unconfirmed` : l'option à ajouter.
    CliSession = "cli.session" ("scheme", "host"),
    /// Authentification par défi, en mode détaillé. `protocol` : `Digest`, `NTLM` ou `Kerberos`.
    CliLogin = "cli.login" ("protocol"),
    CliLoginProxy = "cli.login_proxy" ("protocol"),
    /// Proxy employé et ce qui l'a choisi, en mode détaillé. `CliDirect…` : un script a préféré s'en passer.
    CliProxyChosen = "cli.proxy_chosen" ("proxy"),
    CliProxyEnvironment = "cli.proxy_environment" ("proxy"),
    CliProxySystem = "cli.proxy_system" ("proxy"),
    CliProxyScript = "cli.proxy_script" ("proxy"),
    CliProxyDetected = "cli.proxy_detected" ("proxy"),
    CliDirectScript = "cli.direct_script" (),
    CliDirectDetected = "cli.direct_detected" (),
    /// Le script de configuration du proxy n'a pas servi. `problem` : pourquoi.
    CliScriptSkipped = "cli.script_skipped" ("problem"),
    /// Negotiate a employé NTLM, auprès du serveur puis du proxy.
    CliLoginFallback = "cli.login_fallback" (),
    CliLoginProxyFallback = "cli.login_proxy_fallback" (),
    CliPrompt = "cli.prompt" ("name"),
    CliPassphrase = "cli.passphrase" (),
    /// Pas de terminal où la demander. `variable` : celle qui peut la donner.
    CliNoTerminal = "cli.no_terminal" ("variable"),
    /// Où répondre à `secrets.copy`.
    CliCopy = "cli.copy" (),
    /// Un secret manque, et ce dossier en a sous une autre identité.
    CliRenewed = "cli.renewed" (),
    /// Avant l'adresse à ouvrir dans le navigateur.
    CliBrowser = "cli.browser" (),
    /// Même chose, quand l'adresse contient un secret : masquée, elle ne se recopie pas.
    CliBrowserSecret = "cli.browser_secret" (),
    /// Rien ne s'est ouvert, et l'adresse contient un secret.
    CliBrowserFailed = "cli.browser_failed" (),
    /// Pas de terminal, donc personne pour répondre dans le navigateur.
    CliNoBrowser = "cli.no_browser" (),
    /// Suite de `oauth.token_needed` : la commande ne garde pas de jeton.
    CliNoToken = "cli.no_token" (),
    CliOutput = "cli.output" (),
    CliConsole = "cli.console" (),
    CliCancelled = "cli.cancelled" (),
    CliScripts = "cli.scripts" (),
    CliAssertions = "cli.assertions" (),
    CliActions = "cli.actions" (),
    /// Certificat client présenté à un serveur, en mode détaillé.
    CliClientCertificate = "cli.client_certificate" ("subject", "fingerprint"),
    CliExternalSecrets = "cli.external_secrets" (),
    /// Secret externe qui n'a pas pu être lu. `location` : coffre choisi et emplacement. `problem` : texte de l'erreur.
    CliExternal = "cli.external" ("name", "location", "problem"),
    /// Suite de `external.unconfirmed` : l'option à ajouter, et les coffres de ce poste.
    CliExternalAllow = "cli.external_allow" ("names"),
    /// `--allow-vault` nomme un coffre qui n'est ni réglé sur ce poste, ni donné par les variables d'environnement. La valeur
    /// de l'option n'est pas citée : elle peut être une adresse, ou un secret collé là par erreur.
    CliExternalUnknown = "cli.external_unknown" (),
    CliDiscarded = "cli.discarded" ("count"),
    CliEndUnconfirmed = "cli.end_unconfirmed" (),
    /// `problem` : texte de l'erreur `net.tls_*` passée outre.
    CliCertificate = "cli.certificate" ("problem"),
}

impl Serialize for Code {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[derive(Clone, Serialize)]
pub struct Error {
    pub code: Code,
    pub params: BTreeMap<&'static str, String>,
    /// Champ fautif du document lu, en pointeur JSON, quand ni le code ni un paramètre ne le disent. Pour l'interface : le
    /// texte de l'erreur ne le cite pas.
    #[serde(skip)]
    pub field: Option<String>,
    #[serde(skip)]
    cause: Option<Arc<dyn std::error::Error + Send + Sync>>,
}

impl Error {
    /// Voir la règle du module : aucun secret dans `params`.
    pub fn new<const N: usize>(code: Code, params: [(&'static str, String); N]) -> Self {
        let params = BTreeMap::from(params);
        debug_assert!(
            params.len() == code.params().len()
                && code.params().iter().all(|name| params.contains_key(name)),
            "{} attend les paramètres {:?}",
            code.as_str(),
            code.params()
        );
        Self {
            code,
            params,
            field: None,
            cause: None,
        }
    }

    /// Désigne le champ fautif, sauf si l'erreur le fait déjà.
    pub fn on(self, field: impl Into<String>) -> Self {
        Self {
            field: self.field.or_else(|| Some(field.into())),
            ..self
        }
    }

    /// Joint l'erreur d'origine, accessible par `source()` seulement : elle peut citer le fichier.
    pub fn caused_by(self, cause: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        let cause: Box<dyn std::error::Error + Send + Sync> = cause.into();
        Self {
            cause: Some(cause.into()),
            ..self
        }
    }
}

/// La cause est signalée par « .. », sans son texte.
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Error")
            .field("code", &self.code)
            .field("params", &self.params)
            .finish_non_exhaustive()
    }
}

/// Forme technique, sans traduction. Pour l'utilisateur : [`crate::i18n::message`].
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code.as_str())?;
        self.params
            .iter()
            .try_for_each(|(name, value)| write!(f, " {name}={value}"))
    }
}

/// Même code, mêmes paramètres : la cause ne compte pas.
impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        (self.code, &self.params) == (other.code, &other.params)
    }
}

impl Eq for Error {}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as _)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_have_distinct_texts() {
        let texts: std::collections::BTreeSet<_> = Code::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(texts.len(), Code::ALL.len());
    }

    #[test]
    fn serializes_code_and_params_but_never_the_cause() {
        let error = Error::new(Code::ModelText, [("path", "/http/url".to_owned())])
            .caused_by("extrait du fichier : motdepasse");
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            r#"{"code":"model.text","params":{"path":"/http/url"}}"#
        );
        assert_eq!(error.to_string(), "model.text path=/http/url");
        assert!(!format!("{error:?}").contains("motdepasse"));
        let cause = std::error::Error::source(&error).unwrap();
        assert_eq!(cause.to_string(), "extrait du fichier : motdepasse");
    }

    #[test]
    #[should_panic(expected = "model.text")]
    fn missing_param_is_caught_during_development() {
        let _ = Error::new(Code::ModelText, []);
    }

    #[test]
    #[should_panic(expected = "model.text")]
    fn misspelled_param_is_caught_during_development() {
        let _ = Error::new(Code::ModelText, [("chemin", String::new())]);
    }
}
