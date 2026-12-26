//! Lectures d'un texte : échappements d'URL, de formulaire, de JSON, de XML et de HTML, base64.

use memchr::{memchr, memchr2};
use std::collections::HashMap;
use std::sync::LazyLock;

/// Octets d'un échappement, au plus : `\ud834\udd1e`, `%F0%9D%84%9E`, `&#x0001D11E;`.
pub(super) const LONGEST_ESCAPE: usize = 12;

/// Ce qu'un octet du texte peut vouloir dire.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    /// Le texte tel quel.
    Plain,
    /// `%C3%a9` vaut `é`. Un `+` reste un `+`.
    Percent,
    /// `%E9` vaut `é` : ce qui n'est pas de l'UTF-8 se lit en ISO-8859-1.
    Latin,
    /// Comme [`Self::Percent`], avec `+` pour l'espace.
    Form,
    /// Échappements d'une chaîne JSON, paires de demi-codes UTF-16 comprises.
    Json,
    /// Entités de XML et de HTML : `&amp;`, `&#233;`, `&#xE9;`, `&eacute;`.
    Entity,
}

impl Reading {
    /// Premier octet de `text` qui peut commencer un échappement.
    pub fn next_escape(self, text: &[u8]) -> Option<usize> {
        match self {
            Self::Plain => None,
            Self::Percent | Self::Latin => memchr(b'%', text),
            Self::Form => memchr2(b'%', b'+', text),
            Self::Json => memchr(b'\\', text),
            Self::Entity => memchr(b'&', text),
        }
    }

    /// Décode l'échappement qui ouvre `text` dans `out`, et rend le nombre d'octets lus. Ne regarde rien au-delà de
    /// [`LONGEST_ESCAPE`].
    pub fn decode(self, text: &[u8], out: &mut Vec<u8>) -> Option<usize> {
        match self {
            Self::Plain => None,
            Self::Form if text[0] == b'+' => {
                out.push(b' ');
                Some(1)
            }
            Self::Percent | Self::Form => percent(text, false, out),
            Self::Latin => percent(text, true, out),
            Self::Json => json(text, out),
            Self::Entity => entity(text, out),
        }
    }
}

/// Un caractère entier, `%C3%A9`, sinon un seul octet : de l'ISO-8859-1 si `is_latin`.
fn percent(text: &[u8], is_latin: bool, out: &mut Vec<u8>) -> Option<usize> {
    let start = out.len();
    for read in [3, 6, 9, 12] {
        let code = text
            .get(read - 3..read)
            .and_then(|code| code.strip_prefix(b"%"));
        let Some(byte) = code.and_then(hex) else {
            break;
        };
        out.push(byte as u8);
        if std::str::from_utf8(&out[start..]).is_ok() {
            return Some(read);
        }
    }
    let first = *out.get(start)?;
    out.truncate(start);
    if is_latin {
        out.extend_from_slice(char::from(first).encode_utf8(&mut [0; 2]).as_bytes());
    } else {
        out.push(first);
    }
    Some(3)
}

fn json(text: &[u8], out: &mut Vec<u8>) -> Option<usize> {
    let short = match text.get(1)? {
        b'u' => return json_unicode(text, out),
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        b'b' => 8,
        b'f' => 12,
        same @ (b'"' | b'\\' | b'/') => *same,
        _ => return None,
    };
    out.push(short);
    Some(2)
}

fn json_unicode(text: &[u8], out: &mut Vec<u8>) -> Option<usize> {
    let unit = |at: usize| {
        let digits = text.get(at..at + 6)?.strip_prefix(b"\\u")?;
        u16::try_from(hex(digits)?).ok()
    };
    let units = [Some(unit(0)?), unit(6)];
    let decoded = char::decode_utf16(units.into_iter().flatten())
        .next()?
        .ok()?;
    out.extend_from_slice(decoded.encode_utf8(&mut [0; 4]).as_bytes());
    Some(6 * decoded.len_utf16())
}

fn entity(text: &[u8], out: &mut Vec<u8>) -> Option<usize> {
    let near = &text[1..text.len().min(LONGEST_ESCAPE)];
    let end = near.iter().position(|byte| *byte == b';')?;
    let decoded = match &near[..end] {
        [b'#', b'x' | b'X', digits @ ..] if !digits.is_empty() => char::from_u32(hex(digits)?)?,
        [b'#', digits @ ..] if !digits.is_empty() => char::from_u32(number(digits, 10)?)?,
        name => named(std::str::from_utf8(name).ok()?)?,
    };
    out.extend_from_slice(decoded.encode_utf8(&mut [0; 4]).as_bytes());
    Some(end + 2)
}

/// Entités de l'ISO-8859-1, dans l'ordre d'Unicode à partir de `U+00A0`.
const LATIN_NAMES: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg \
    plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc \
    Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc \
    Otilde Ouml times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig \
    ccedil egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash \
    ugrave uacute ucirc uuml yacute thorn yuml";

/// Les autres de HTML 4, chacune après son caractère : à elles toutes, ce qu'écrit `htmlentities()` de PHP. Puis la
/// ponctuation d'un mot de passe, que seuls les noms de HTML 5 savent échapper. Il en reste deux mille.
const OTHER_NAMES: &str = "\
    \"quot &amp 'apos <lt >gt ŒOElig œoelig ŠScaron šscaron ŸYuml ƒfnof ˆcirc ˜tilde ΑAlpha ΒBeta ΓGamma ΔDelta \
    ΕEpsilon ΖZeta ΗEta ΘTheta ΙIota ΚKappa ΛLambda ΜMu ΝNu ΞXi ΟOmicron ΠPi ΡRho ΣSigma ΤTau ΥUpsilon ΦPhi ΧChi \
    ΨPsi ΩOmega αalpha βbeta γgamma δdelta εepsilon ζzeta ηeta θtheta ιiota κkappa λlambda μmu νnu ξxi οomicron πpi \
    ρrho ςsigmaf σsigma τtau υupsilon φphi χchi ψpsi ωomega ϑthetasym ϒupsih ϖpiv \u{2002}ensp \u{2003}emsp \
    \u{2009}thinsp \u{200c}zwnj \u{200d}zwj \u{200e}lrm \u{200f}rlm –ndash —mdash ‘lsquo ’rsquo ‚sbquo “ldquo \
    ”rdquo „bdquo †dagger ‡Dagger •bull …hellip ‰permil ′prime ″Prime ‹lsaquo ›rsaquo ‾oline ⁄frasl €euro ℑimage \
    ℘weierp ℜreal ™trade ℵalefsym ←larr ↑uarr →rarr ↓darr ↔harr ↵crarr ⇐lArr ⇑uArr ⇒rArr ⇓dArr ⇔hArr ∀forall ∂part \
    ∃exist ∅empty ∇nabla ∈isin ∉notin ∋ni ∏prod ∑sum −minus ∗lowast √radic ∝prop ∞infin ∠ang ∧and ∨or ∩cap ∪cup \
    ∫int ∴there4 ∼sim ≅cong ≈asymp ≠ne ≡equiv ≤le ≥ge ⊂sub ⊃sup ⊄nsub ⊆sube ⊇supe ⊕oplus ⊗otimes ⊥perp ⋅sdot ⌈lceil \
    ⌉rceil ⌊lfloor ⌋rfloor 〈lang 〉rang ◊loz ♠spades ♣clubs ♥hearts ♦diams \
    \tTab \nNewLine !excl \"QUOT #num $dollar %percnt &AMP (lpar )rpar *ast *midast +plus ,comma .period /sol \
    :colon ;semi <LT =equals >GT ?quest @commat [lbrack [lsqb \\bsol ]rbrack ]rsqb ^Hat _UnderBar _lowbar `grave \
    {lbrace {lcub |verbar |vert }rbrace }rcub";

fn named(name: &str) -> Option<char> {
    static NAMES: LazyLock<HashMap<&str, char>> = LazyLock::new(|| {
        let others = OTHER_NAMES.split(' ').filter_map(|written| {
            let known = written.chars().next()?;
            Some((&written[known.len_utf8()..], known))
        });
        let latin = LATIN_NAMES.split(' ').zip('\u{a0}'..='\u{ff}');
        latin.chain(others).collect()
    });
    NAMES.get(name).copied()
}

fn hex(digits: &[u8]) -> Option<u32> {
    number(digits, 16)
}

/// Jamais plus de huit chiffres hexadécimaux ou de neuf décimaux, voir [`LONGEST_ESCAPE`] : le nombre tient.
fn number(digits: &[u8], radix: u32) -> Option<u32> {
    let digit = |value: u32, byte: &u8| Some(value * radix + char::from(*byte).to_digit(radix)?);
    digits.iter().try_fold(0, digit)
}

/// Valeur d'un caractère base64, dans l'un ou l'autre alphabet.
pub(super) fn sextet(digit: u8) -> Option<u8> {
    Some(SEXTETS[usize::from(digit)]).filter(|value| *value < 64)
}

const SEXTETS: [u8; 256] = {
    let digits = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut values = [64; 256];
    let mut value: u8 = 0;
    while value < 62 {
        values[digits[value as usize] as usize] = value;
        value += 1;
    }
    values[b'+' as usize] = 62;
    values[b'-' as usize] = 62;
    values[b'/' as usize] = 63;
    values[b'_' as usize] = 63;
    values
};
