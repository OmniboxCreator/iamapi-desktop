use super::*;
use proptest::prelude::*;

fn pretty(text: &str) -> String {
    format(text, Syntax::Xml).unwrap_or_else(|error| panic!("{text} : {error}"))
}

#[test]
fn elements_are_laid_out_and_their_content_is_untouched() {
    let text = "<?xml version=\"1.0\"?><!DOCTYPE a [<!ENTITY e \"x>]\"><!-- it's --><?p it's?>]><!-- début -->\
        <a  x=\"1  2\"\n y = 'a>b'><b> texte &e; &#233;  </b><c/><d></d><e>  </e><!-- <f> --><g><h>1</h></g><![CDATA[]]></a>";
    // Du CDATA est du texte : `a` garde donc ses blancs.
    let verbatim = "<?xml version=\"1.0\"?>\n<!DOCTYPE a [<!ENTITY e \"x>]\"><!-- it's --><?p it's?>]>\n<!-- début -->\n\
        <a x=\"1  2\" y='a>b'><b> texte &e; &#233;  </b><c/><d></d><e>  </e><!-- <f> --><g><h>1</h></g><![CDATA[]]></a>";
    assert_eq!(pretty(text), verbatim);
    let laid = r#"<?xml version="1.0"?>
<!DOCTYPE a [<!ENTITY e "x>]"><!-- it's --><?p it's?>]>
<!-- début -->
<a x="1  2" y='a>b'>
  <b> texte &e; &#233;  </b>
  <c/>
  <d></d>
  <e>  </e>
  <!-- <f> -->
  <g>
    <h>1</h>
  </g>
</a>"#;
    let text = text.replace("<![CDATA[]]>", "\n\n");
    assert_eq!(pretty(&text), laid);
    assert_eq!(pretty(laid), laid);
    assert_eq!(pretty(" \n"), "");
}

/// Le texte peut n'arriver qu'après des éléments déjà lus.
#[test]
fn mixed_content_keeps_every_blank() {
    for text in [
        "<p>Un <b>mot</b> <i>puis</i> fin</p>",
        "<p> <b>mot</b> <i> <u>puis</u> </i>\n fin</p>",
        "<p> <b/> <![CDATA[ ]]></p>",
        "<p> <b/> &nbsp;</p>",
        "<p xml:space=\"preserve\"> <b> <c/> </b> </p>",
    ] {
        assert_eq!(pretty(text), text);
        assert_eq!(
            pretty(&format!("<r> {text}</r>")),
            format!("<r>\n  {text}\n</r>")
        );
    }
    assert_eq!(
        pretty("<p xml:space='default'> <b/> </p>"),
        "<p xml:space='default'>\n  <b/>\n</p>"
    );
}

/// Une entité externe ou une bombe d'entités reste du texte.
#[test]
fn no_entity_is_resolved() {
    let bomb = "<!DOCTYPE a [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;\"><!ENTITY x SYSTEM \"file:///etc/passwd\">]>\n<a>&b;&x;</a>";
    assert_eq!(pretty(bomb), bomb);
}

#[test]
fn variables_are_copied_as_written() {
    for (text, expected) in [
        (
            "<a><b>{{v}}</b><c d=\"{{w}}\" e={{x}} {{attributs}}/></a>",
            "<a>\n  <b>{{v}}</b>\n  <c d=\"{{w}}\" e={{x}} {{attributs}}/>\n</a>",
        ),
        ("<{{t}}><b/></{{t}}>", "<{{t}}>\n  <b/>\n</{{t}}>"),
        ("<a> <b/> {{suite}}</a>", "<a> <b/> {{suite}}</a>"),
        ("{{enveloppe}}", "{{enveloppe}}"),
    ] {
        assert_eq!(pretty(text), expected);
    }
}

#[test]
fn a_fault_says_where_and_what_is_expected() {
    for (text, expected) in [
        ("<a>\n<b></a>", "2:4 tag"),
        ("<a><b/>\n", "1:7 tag"),
        ("<a>é", "1:4 tag"),
        ("</a>", "1:1 tag"),
        ("bonjour", "1:1 tag"),
        ("{\"a\":1}", "1:1 tag"),
        ("<a/><b/>", "1:5 end"),
        ("<a/> x", "1:6 end"),
        ("<a></a></a>", "1:8 end"),
        ("<a>1 < 2</a>", "1:6 tag"),
        ("<a b></a>", "1:1 tag"),
        ("<a b=1/>", "1:6 quote"),
        ("<a b=\"1/>", "1:6 quote"),
        ("<a b=\"1><c/>\"/>", "1:6 quote"),
        ("<a b=\"1\"c=\"2\"/>", "1:1 tag"),
        ("<a", "1:1 tag"),
        ("<a/ >", "1:1 tag"),
        ("<a></a b>", "1:4 tag"),
        ("<a><!-- x</a>", "1:4 tag"),
        ("<a><!--></a>", "1:4 tag"),
        ("<a><![CDATA[ x</a>", "1:4 tag"),
        ("<!DOCTYPE a [", "1:1 tag"),
        ("<?xml ", "1:1 tag"),
        ("<!-- seul -->", "1:13 tag"),
    ] {
        assert_eq!(fault(format(text, Syntax::Xml)), expected, "{text}");
    }
}

#[test]
fn the_closing_tag_of_a_formatted_element_is_found() {
    let text = "<a>\n  <a x=\">\">\n    <a/>\n    <!-- </a> -->\n  </a>\n</a>\nsuite < fausse";
    let closing = |from: usize| {
        closing_tag(&text.as_bytes()[from..])
            .unwrap()
            .map(|at| from + at as usize)
    };
    assert_eq!(closing(0), text.rfind("</a>"));
    assert_eq!(closing(6), text.find("  </a>").map(|at| at + 2));
    assert_eq!(closing(22), None);
    assert_eq!(closing_tag(&b"<a><b></b>"[..]).unwrap(), None);
    assert_eq!(closing_tag(&b"<a><b c=\"</a>"[..]).unwrap(), None);
}

#[test]
fn only_a_lone_opening_tag_can_be_folded() {
    for line in ["<a>", "    <s:b c=\"1\" d='>'>"] {
        assert!(is_opening_tag(line), "{line}");
    }
    for line in [
        "",
        "<a/>",
        "</a>",
        "<a>x</a>",
        "<a><b>",
        "<!-- a -->",
        "<?a?>",
        "x <a>",
        "<a b=\"",
        "<a b=\">",
    ] {
        assert!(!is_opening_tag(line), "{line}");
    }
}

proptest! {
    /// Lu en une fois ou par morceaux, le résultat est le même. Il ne change plus ensuite, et ne perd rien.
    #[test]
    fn formatting_is_stable_and_loses_nothing(
        parts in prop::collection::vec(prop::sample::select(vec![
            "<a>", "</a>", "<b c=\"1 2\">", "</b>", "<d/>", " ", "\n  ", "é ", "<!-- - -- x -->", "<![CDATA[ ] ]] > ]]>", "<?p ? ?>", "&x;",
        ]), 0..16),
        piece in 1..9_usize,
    ) {
        let text = format!("<r>{}</r>", parts.concat());
        let whole = super::streamed(&text, Syntax::Xml, usize::MAX);
        let pieces = super::streamed(&text, Syntax::Xml, piece);
        match (whole, pieces) {
            (Ok(out), Ok(pieces)) => {
                prop_assert_eq!(&out, &pieces);
                prop_assert_eq!(&pretty(&out), &out);
                let bare = |text: &str| text.replace([' ', '\n'], "");
                prop_assert_eq!(bare(&out), bare(&text));
            }
            (Err(Refusal::Syntax(one)), Err(Refusal::Syntax(other))) => prop_assert_eq!(one, other),
            (one, other) => prop_assert!(false, "{:?} / {:?}", one, other),
        }
    }
}
