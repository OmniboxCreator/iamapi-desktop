//! Options de curl : leur nom, leur lettre, et si une valeur les suit.
//!
//! Relevé de `curl --help all`, version 8.14.1 ; un essai compare les deux. Une option qui attend une valeur doit être connue
//! même quand elle ne sert à rien ici : sa valeur passerait sinon pour une adresse.

/// `lettre:nom=` : la lettre est facultative, `=` annonce une valeur.
const TABLE: &str = "\
    abstract-unix-socket= alt-svc= anyauth a:append aws-sigv4= basic ca-native cacert= capath= E:cert= cert-status \
    cert-type= ciphers= compressed compressed-ssh K:config= connect-timeout= connect-to= C:continue-at= b:cookie= \
    c:cookie-jar= create-dirs create-file-mode= crlf crlfile= curves= d:data= data-ascii= data-binary= data-raw= \
    data-urlencode= delegation= digest q:disable disable-eprt disable-epsv disallow-username-in-url dns-interface= \
    dns-ipv4-addr= dns-ipv6-addr= dns-servers= doh-cert-status doh-insecure doh-url= dump-ca-embed D:dump-header= \
    ech= egd-file= engine= etag-compare= etag-save= expect100-timeout= f:fail fail-early fail-with-body false-start \
    F:form= form-escape form-string= ftp-account= ftp-alternative-to-user= ftp-create-dirs ftp-method= ftp-pasv \
    P:ftp-port= ftp-pret ftp-skip-pasv-ip ftp-ssl-ccc ftp-ssl-ccc-mode= ftp-ssl-control G:get g:globoff \
    happy-eyeballs-timeout-ms= haproxy-clientip= haproxy-protocol I:head H:header= h:help= hostpubmd5= \
    hostpubsha256= hsts= http0.9 0:http1.0 http1.1 http2 http2-prior-knowledge http3 http3-only \
    ignore-content-length include k:insecure interface= ip-tos= ipfs-gateway= 4:ipv4 6:ipv6 json= \
    j:junk-session-cookies keepalive-cnt= keepalive-time= key= key-type= krb= libcurl= limit-rate= l:list-only \
    local-port= L:location location-trusted login-options= mail-auth= mail-from= mail-rcpt= mail-rcpt-allowfails \
    M:manual max-filesize= max-redirs= m:max-time= metalink mptcp negotiate n:netrc netrc-file= netrc-optional \
    ::next no-alpn N:no-buffer no-clobber no-keepalive no-npn no-progress-meter no-sessionid noproxy= ntlm ntlm-wb \
    oauth2-bearer= o:output= output-dir= Z:parallel parallel-immediate parallel-max= pass= path-as-is pinnedpubkey= \
    post301 post302 post303 preproxy= #:progress-bar proto= proto-default= proto-redir= x:proxy= proxy-anyauth \
    proxy-basic proxy-ca-native proxy-cacert= proxy-capath= proxy-cert= proxy-cert-type= proxy-ciphers= \
    proxy-crlfile= proxy-digest proxy-header= proxy-http2 proxy-insecure proxy-key= proxy-key-type= proxy-negotiate \
    proxy-ntlm proxy-pass= proxy-pinnedpubkey= proxy-service-name= proxy-ssl-allow-beast proxy-ssl-auto-client-cert \
    proxy-tls13-ciphers= proxy-tlsauthtype= proxy-tlspassword= proxy-tlsuser= proxy-tlsv1 U:proxy-user= proxy1.0= \
    p:proxytunnel pubkey= Q:quote= random-file= r:range= rate= raw e:referer= J:remote-header-name O:remote-name \
    remote-name-all R:remote-time remove-on-error X:request= request-target= resolve= retry= retry-all-errors \
    retry-connrefused retry-delay= retry-max-time= sasl-authzid= sasl-ir service-name= S:show-error i:show-headers \
    sigalgs= s:silent skip-existing socks4= socks4a= socks5= socks5-basic socks5-gssapi socks5-gssapi-nec \
    socks5-gssapi-service= socks5-hostname= Y:speed-limit= y:speed-time= ssl ssl-allow-beast ssl-auto-client-cert \
    ssl-no-revoke ssl-reqd ssl-revoke-best-effort ssl-sessions= 2:sslv2 3:sslv3 stderr= styled-output \
    suppress-connect-headers tcp-fastopen tcp-nodelay t:telnet-option= tftp-blksize= tftp-no-options z:time-cond= \
    tls-earlydata tls-max= tls13-ciphers= tlsauthtype= tlspassword= tlsuser= 1:tlsv1 tlsv1.0 tlsv1.1 tlsv1.2 tlsv1.3 \
    tr-encoding trace= trace-ascii= trace-config= trace-ids trace-time unix-socket= T:upload-file= upload-flags= \
    url= url-query= B:use-ascii u:user= A:user-agent= variable= v:verbose V:version vlan-priority= w:write-out= \
    xattr \
";

/// Option lue sur la ligne.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Known {
    pub name: &'static str,
    pub has_value: bool,
}

/// Argument de la commande.
pub(super) enum Arg {
    Option {
        known: Known,
        value: String,
        /// `--no-…` : l'option est retirée.
        is_off: bool,
    },
    /// Inconnue. `is_open` : le mot suivant est peut-être sa valeur, comme pour `--expand-header` et les siennes, que
    /// `curl --help all` ne dit pas.
    Unknown {
        name: String,
        is_open: bool,
    },
    /// Mot qui suit une option inconnue : sa valeur, ou une adresse.
    Doubtful(String),
    Address(String),
}

fn table() -> impl Iterator<Item = (Option<char>, Known)> {
    TABLE.split_ascii_whitespace().map(|entry| {
        // La lettre de `--next` est elle-même `:`.
        let (letter, name) = match entry.get(1..2) {
            Some(":") => (entry.chars().next(), &entry[2..]),
            _ => (None, entry),
        };
        let name_only = name.trim_end_matches('=');
        let known = Known {
            name: name_only,
            has_value: name_only.len() < name.len(),
        };
        (letter, known)
    })
}

/// Le nom entier, ou un début qu'aucune autre option ne partage : curl l'a accepté jusqu'à sa version 8.
pub(super) fn long(name: &str) -> Option<Known> {
    let known = || table().map(|(_, known)| known);
    known().find(|known| known.name == name).or_else(|| {
        let mut starting = known().filter(|known| known.name.starts_with(name));
        let only = starting.next().filter(|_| !name.is_empty())?;
        starting.next().is_none().then_some(only)
    })
}

fn short(letter: char) -> Option<Known> {
    let mut table = table().filter(|(known, _)| *known == Some(letter));
    table.next().map(|(_, known)| known)
}

/// Lit les mots qui suivent `curl`. `--next` commence une autre requête : la lecture s'arrête là, ce mot compris.
pub(super) fn read(words: Vec<String>) -> Vec<Arg> {
    let mut args = Vec::new();
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        if word == "--" {
            args.extend(words.by_ref().map(Arg::Address));
        } else if let Some(name) = word.strip_prefix("--") {
            let (name, glued) = match name.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (name, None),
            };
            args.push(long_option(name, glued, &mut words));
        } else if let Some(letters) = word.strip_prefix('-').filter(|rest| !rest.is_empty()) {
            letters_of(letters, &mut words, &mut args);
        } else if let Some(Arg::Unknown { is_open: true, .. }) = args.last() {
            args.push(Arg::Doubtful(word));
        } else {
            args.push(Arg::Address(word));
        }
        if matches!(args.last(), Some(Arg::Option { known, .. }) if known.name == "next") {
            break;
        }
    }
    args
}

fn long_option(name: &str, glued: Option<String>, words: &mut impl Iterator<Item = String>) -> Arg {
    if let Some(known) = long(name) {
        let value = match known.has_value {
            true => glued.or_else(|| words.next()),
            false => None,
        };
        return Arg::Option {
            known,
            value: value.unwrap_or_default(),
            is_off: false,
        };
    }
    let off = name.strip_prefix("no-").and_then(long);
    match off.filter(|known| !known.has_value) {
        Some(known) => Arg::Option {
            known,
            value: String::new(),
            is_off: true,
        },
        None => Arg::Unknown {
            name: format!("--{name}"),
            is_open: glued.is_none(),
        },
    }
}

/// `-sSLk`, `-XPOST`, `-uuser:x` : la première lettre qui attend une valeur prend la suite du mot, ou le mot suivant.
fn letters_of(letters: &str, words: &mut impl Iterator<Item = String>, args: &mut Vec<Arg>) {
    for (at, letter) in letters.char_indices() {
        let Some(known) = short(letter) else {
            args.push(Arg::Unknown {
                name: format!("-{letter}"),
                is_open: true,
            });
            continue;
        };
        let rest = &letters[at + letter.len_utf8()..];
        let value = match (known.has_value, rest) {
            (false, _) => String::new(),
            (true, "") => words.next().unwrap_or_default(),
            (true, rest) => rest.to_owned(),
        };
        args.push(Arg::Option {
            known,
            value,
            is_off: false,
        });
        if known.has_value {
            return;
        }
    }
}
