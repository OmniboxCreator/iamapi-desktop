//! Fichiers d'exemple. Dans le code plutôt qu'en `.yml` : Git ou un éditeur abîmerait les
//! retours chariot, la marque d'ordre des octets et l'absence de saut de ligne final.

const COMMENTS: &str = "\
# En-tête du fichier
# sur deux lignes

info: # à côté d'une clé
  # avant le nom
  name: Créer # après le nom
  seq: 2   # après un nombre
  # dernier commentaire d'info

# Partie réseau, isolée

# collé à http
http:
  url: https://exemple.test/a # l'adresse
  headers: # la liste
    # premier
    - name: Accept # nom
      # entre deux clés
      value: application/json # valeur
      # fin du premier
    # second, collé
    - name: X-Deux
      value: \"2\"

    # isolé au milieu

    - name: X-Trois
      value: '3'
    # - name: X-Quatre
    #   value: 4
  # avant le corps
  body:
    type: json
    data: |- # commentaire d'en-tête
      {
        # ceci n'est pas un commentaire
        \"a\": 1
      }
# fin du fichier
";

const QUOTES: &str = "\
nu: texte simple
simple: 'l''apostrophe'
double: \"dit \\\"oui\\\"\\tpuis \\\\ fin\"
inutile_simple: 'rien'
inutile_double: \"rien\"
vide_simple: ''
vide_double: \"\"
json: '{\"a\": \"b\"}'
liste:
  - 'x'
  - \"y\"
  - z
'clé entre guillemets': 1
\"autre: clé\": 2
";

const BLOCKS: &str = "\
strip: |-
  ligne 1

  ligne 3
clip: |
    quatre espaces
      et plus
    fin
keep: |+
  garde

plie: >
  un paragraphe replié
  sur trois lignes
  de texte

  second paragraphe
plie_strip: >-
  a
  b

    décalé
  c
chiffre: |2-
    commence par deux espaces
  fin
note: |- # explication
  x
dans:
  - |
    élément
  - >-
    replié
    encore
  - code: |-
      if (a) {
        b();
      }
    type: tests
vide: |-
apres: 1
fin: |
  dernier
";

const MULTILINE: &str = "\
nu: commence ici
  continue là
  et finit
simple: 'un
  deux

  trois'
double: \"un
  deux\\n
  trois \\
  quatre\"
dessous:
  valeur seule sur sa ligne
apres: 1
";

const LOOKALIKES: &str = "\
nombre: 42
texte_nombre: \"42\"
flottant: 1.0
texte_flottant: '1.10'
expo: 1e3
hexa: 0x1F
octal: 0o17
zero_devant: 017
grand: 12345678901234567890
souligne: 1_000
vrai: true
texte_vrai: \"true\"
oui: yes
nul: null
tilde: ~
texte_nul: 'null'
date: 2026-01-01
horodatage: 2026-01-01T10:00:00Z
heure: 12:30
version: 1.2.3
pas_un_nombre: .nan
";

const SPECIAL: &str = "\
variable: \"{{host}}/users\"
variable_simple: '{{host}}/users'
milieu: https://{{host}}/users?a=1#ancre
tiret: '- x'
diese: \"#x\"
arobase: \"@x\"
accent: \"`x\"
pourcent: \"%x\"
exclamation: '!x'
esperluette: \"&x\"
etoile: \"*x\"
question: '? x'
deux_points: 'a: b'
crochet: '[x]'
accolade: \"{x}\"
barre: '|'
chevron: \">\"
colle: a:b#c
option: -x
";

const UNKNOWN: &str = "\
info:
  name: x
  type: http
futur:
  mode: rapide
  options: {a: [1, 2], b: null}
  liste:
    -
    - ~
    - k: v
http:
  url: /a
  inconnu: { profond: { encore: oui } }
";

const ANCHORS: &str = "\
base: &entete
  name: Accept
  value: application/json
texte: &t bonjour
http:
  headers:
    - *entete
    - name: X
      value: *t
  copie: *entete
fin: 1
";

const FLOW: &str = "\
info: {name: a, type: http, seq: 1}
tags: [smoke, \"lent\", 'x']
params:
  - { name: id, value: \"42\", type: path }
  - { name: debug, value: \"1\", type: query, disabled: true } # inactif
vides: { liste: [], objet: {} }
etale: [
  un, # premier
  deux,
  # avant trois
  trois
  ]
objet: {
  a: 1,
  \"b\":2, # b
  }
paire: [a: 1, {b: 2}, seul]
";

const INDENTLESS: &str = "\
http:
  headers:
  - name: A
    value: 1
  - name: B
    value: 2
  url: /x
tags:
- un
- deux
";

const WIDE: &str = "\
info:
    name: large
    tags:
        -   un
        -   deux
http:
    headers:
        -   name: A
            value: a

        -   name: B
            value: b

        -   name: C
            value: c
";

const ODD: &str = "\
---
? explicite
: valeur
? objet
: a: 1
  b: 2
vide:
a_vide_commente: # rien
1: clé numérique
liste:
  - - a
    - b
  - - c
  -
  - # commentaire
    x: 1
...
# après la fin
";

/// Écrit par npm `yaml` 2.9.1 : textes finis par des blancs, caractères de contrôle.
const BRUNO: &str = "\
info:
  name: \"mal d\u{80}cod\u{99}\"
runtime:
  scripts:
    - type: before-request
      code: |-
        a();
        b(); \x20
    - type: after-response
      code: |+
        c();
         \x20
    - type: tests
      code: \"test(\\\"ok\\\", () => {

        \\  expect(res.status).to.equal(200);


        \\  a('\\\\d'); \\\x20

        });

        \\  \"
docs: fin
";

/// Écrit à la main : crochets fermés à la colonne de la clé, blancs et commentaires après une valeur.
const BY_HAND: &str = "\
info:
  name: a
  tags: [
    smoke, # premier
    lent
  ]
http:
  body:
    type: json
    data: \"\"
          # exemple : { \"a\": 1 }
           \x20
  auth: {
    type: basic
  }
  params: [ # à remplir
    ]
  headers:
  # - name: ancien

    - name: A
      value: b
           \x20
    - name: C
      value: |+
        x

       # après
\x20\x20
  url: /x
       \x20
vars:
- [
  1
]
# fin
     # plus loin
          \x20
";

/// Fins de ligne mêlées, comme après l'édition d'un fichier Windows par un outil Unix.
const MIXED: &str = "\
info:\r
  name: a
  seq: 1\r
liste:\r
  - 1
  - 2\r
  - 3
corps: |\r
  x
  y\r
  z\r
etale: \"un\r
  deux
  trois\"\r
fin: 1
";

/// Nom, texte.
pub(super) fn all() -> Vec<(String, String)> {
    let plain = [
        ("commentaires", COMMENTS),
        ("guillemets", QUOTES),
        ("blocs", BLOCKS),
        ("multilignes", MULTILINE),
        ("ressemblances", LOOKALIKES),
        ("speciaux", SPECIAL),
        ("inconnus", UNKNOWN),
        ("ancres", ANCHORS),
        ("flux", FLOW),
        ("sans-retrait", INDENTLESS),
        ("large", WIDE),
        ("rare", ODD),
        ("bruno", BRUNO),
        ("a-la-main", BY_HAND),
        ("fins-melees", MIXED),
        ("sans-fin-texte", "info:\n  name: a\nhttp:\n  url: /x"),
        ("sans-fin-bloc", "a: 1\ndata: |-\n  un\n  deux"),
        (
            "sans-fin-liste",
            "headers:\n  - name: A\n    value: é\n  - name: B\n    value: 2",
        ),
        ("sans-fin-vide", "a: 1\nb:"),
        ("garde-a-la-fin", "a: |+\n  x\n\n\n"),
        ("lignes-vides-a-la-fin", "a: 1\nb: x\n\n\n"),
        ("espaces-en-fin", "a: 1  \nb: x\t# c\nc:   \n  - y  \n"),
    ];
    let owned = |name: &str, text: &str| (name.to_owned(), text.to_owned());
    let mut cases: Vec<_> = plain.iter().map(|(name, text)| owned(name, text)).collect();
    for (name, text) in [
        ("commentaires", COMMENTS),
        ("blocs", BLOCKS),
        ("multilignes", MULTILINE),
        ("flux", FLOW),
    ] {
        cases.push((format!("{name}-crlf"), text.replace('\n', "\r\n")));
    }
    cases.push(("bom".into(), format!("\u{feff}{QUOTES}")));
    cases.push((
        "bom-crlf".into(),
        format!("\u{feff}{}", COMMENTS.replace('\n', "\r\n")),
    ));
    cases
}
